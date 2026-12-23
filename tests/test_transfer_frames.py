import json
import random
import tracemalloc
from hashlib import sha256
from itertools import pairwise
from pathlib import Path

import pytest
from talos_ci import TalosRepository
from talos_ci.remote.frames import (
    Operation,
    Page,
    PageReader,
    Record,
    encode_page,
    fit_prefix,
    page_bytes,
    stream_page,
)
from talos_ci.remote.negotiation import (
    MAX_IN_FLIGHT_BYTES,
    PROBE,
    PROTOCOL_LIMITS,
    READ,
    SUBSET,
    WRITE,
    ByteBudget,
    CapacityError,
    ControlBody,
    ControlError,
    FrameError,
    Key,
    LimitError,
    Limits,
    NegotiationError,
    Outcome,
    encode_outcomes,
    encode_probe,
    encode_probe_request,
    encode_read_request,
    negotiate,
    parse_outcomes,
    parse_probe,
    parse_probe_request,
    parse_read_request,
)

FIXTURES = Path(__file__).parent / "fixtures" / "transfer_v1"
MANIFEST = json.loads((FIXTURES / "manifest.json").read_text())
INPUTS = {
    name: Record(Key(row["kind"], row["key"]), bytes.fromhex(row["payload_hex"]))
    for name, row in MANIFEST["inputs"].items()
}
PAGES = MANIFEST["pages"]


def wire_bytes(spec):
    data = bytes.fromhex((FIXTURES / spec["file"]).read_text())
    assert len(data) == spec["wire_bytes"]
    assert sha256(data).hexdigest() == spec["wire_sha256"]
    return data


def vector(name):
    spec = PAGES[name]
    operation = Operation[spec["operation"].upper()]
    records = tuple(INPUTS[item] for item in spec["records"])
    keys = None if spec["request"] is None else tuple(INPUTS[item].key for item in spec["request"])
    return wire_bytes(spec), Page(operation, records, spec["more"]), keys


def decode(operation, parts, expected=None, **options):
    with PageReader(operation, expected=expected, **options) as reader:
        for part in parts:
            reader.feed(part)
        return reader.finish()


def key_list(count):
    return tuple(Key("chunk", f"{index:064x}") for index in range(count))


def put_integer(wire, offset, width, value):
    return wire[:offset] + value.to_bytes(width, "big") + wire[offset + width :]


@pytest.mark.parametrize("name", PAGES)
def test_pinned_wire_at_every_split_and_truncation(name):
    data, page, keys = vector(name)
    encoded = encode_page(page.operation, page.records, page.more)
    assert encoded.size == len(data)
    assert b"".join(encoded) == data
    for offset in range(len(data) + 1):
        parts = (data[:offset], b"", data[offset:])
        assert decode(page.operation, parts, keys) == page
    assert decode(page.operation, (bytes([octet]) for octet in data), keys) == page
    for end in range(len(data)):
        with pytest.raises(FrameError) as failure:
            decode(page.operation, [data[:end]], keys)
        assert failure.value.code == "truncated"
    with pytest.raises(FrameError) as failure:
        decode(page.operation, [data, b"\0"], keys)
    assert failure.value.code == "trailing_data"


def test_fixture_native_identities_and_import(tmp_path):
    source = TalosRepository.init(tmp_path / "source")
    files = MANIFEST["source_files_utf8"]
    for filename, contents in files.items():
        (source.root / filename).write_bytes(contents.encode("utf-8"))
    source.add(list(files))
    tip = source.commit("fixture", author="Fixture <fixture@example.com>")
    ids = {entry["path"]: entry["artifact_id"] for entry in source.snapshot_tree(tip)["entries"]}
    assert ids["notes.txt"] == INPUTS["artifact"].key.hex

    layout = INPUTS["selected_layout"]
    serialized = MANIFEST["layout_serialized_blake3"]
    assert serialized != layout.key.hex == INPUTS["encoded_chunk"].key.hex
    assert source.export_raw_blob("object", serialized) == layout.payload
    for name, record in INPUTS.items():
        if name != "structural_object":
            assert source.export_raw_blob(record.key.kind, record.key.hex) == record.payload

    target = TalosRepository.init(tmp_path / "target")
    raw, _, keys = vector("write_chunks")
    chunks = decode(Operation.WRITE, [raw], keys).records
    raw, _, keys = vector("read")
    artifact, layout, _ = decode(Operation.READ, [raw], keys).records
    for record in (*chunks, layout, artifact):
        target.import_raw_blob(record.key.kind, record.key.hex, record.payload)
        target._confirm_raw_blobs(record.key.kind, [record.key.hex])
    assert target.read_artifact(artifact.key.hex) == files["notes.txt"].encode("utf-8")

    raw, _, keys = vector("structural_only")
    assert raw == bytes.fromhex(
        "5443423101000001000000000000002c01" + "00" * 32 + "0000000000000003616263"
    )
    fake, = decode(Operation.READ, [raw], keys).records
    with pytest.raises((ValueError, RuntimeError), match="expected"):
        target.import_raw_blob(fake.key.kind, fake.key.hex, fake.payload)


def test_read_resume_exact_suffix_and_legacy_singleton():
    first, page, original = vector("continuation")
    prefix = decode(Operation.READ, [first], original)
    assert prefix == page and prefix.more
    tail, tail_page, expected = vector("continuation_tail")
    suffix = original[len(prefix.records) :]
    assert suffix == expected
    assert decode(Operation.READ, [tail], suffix) == tail_page
    with pytest.raises(FrameError):
        decode(Operation.READ, [tail], original)

    legacy = MANIFEST["legacy_singleton"]
    blob = wire_bytes(legacy)
    assert blob == INPUTS[legacy["record"]].payload
    assert fit_prefix([len(blob)], Limits(max_body_bytes=page_bytes([len(blob)]))) == 1
    with pytest.raises(LimitError) as failure:
        fit_prefix([len(blob)], Limits(max_body_bytes=page_bytes([len(blob)]) - 1))
    assert (failure.value.code, failure.value.index) == ("single_required", 0)
    assert fit_prefix([1, 1, 1], target=100) == 2
    assert fit_prefix([50, 1], target=100) == 1


@pytest.mark.parametrize(
    ("offset", "width", "value", "code"),
    [
        (3, 1, 50, "unsupported_version"),
        (4, 1, 255, "invalid_operation"),
        (5, 1, 2, "invalid_flags"),
        (5, 1, 1, "more_mismatch"),
        (6, 2, 0, "empty_page"),
        (6, 2, 513, "too_many_records"),
        (8, 8, 2**64 - 1, "body_too_large"),
        (8, 8, 3 * 42 - 1, "length_mismatch"),
        (16, 1, 0, "invalid_kind"),
        (49, 8, 0, "empty_payload"),
        (49, 8, 2**64 - 1, "length_mismatch"),
    ],
)
def test_corrupt_headers_are_rejected_before_reserving(offset, width, value, code, monkeypatch):
    wire, _, keys = vector("read")
    budget = ByteBudget()
    monkeypatch.setattr(
        budget, "reserve", lambda *_, **_options: pytest.fail("reserved for malformed headers")
    )
    with PageReader(Operation.READ, expected=keys, budget=budget) as reader:
        with pytest.raises((FrameError, LimitError)) as failure:
            reader.feed(put_integer(wire, offset, width, value)[:57])
        assert failure.value.code == code
        assert budget.used == 0


def test_bad_read_order_counts_and_corruption_after_valid_prefix():
    data, _, keys = vector("read")
    with pytest.raises(FrameError, match="exceeds the request"):
        decode(Operation.READ, [data], keys[:1])
    with pytest.raises(FrameError, match="does not match") as failure:
        decode(Operation.READ, [data], keys[::-1])
    assert failure.value.index == 0

    budget = ByteBudget()
    second = 57 + len(INPUTS["artifact"].payload)
    with PageReader(Operation.READ, expected=keys, budget=budget) as reader:
        reader.feed(data[:second])
        assert budget.used > 0
        with pytest.raises(FrameError, match="repeats") as failure:
            reader.feed(data[16:49] + data[second + 33:])
        assert failure.value.index == 1
        assert budget.used == 0
        with pytest.raises(FrameError, match="closed"):
            reader.finish()


def test_invalid_writes_and_stream_source_changes():
    wire, page, _ = vector("write_chunks")
    second = 57 + len(page.records[0].payload)
    for mutation, code in [
        (put_integer(wire, 5, 1, 1), "invalid_flags"),
        (put_integer(wire, second, 1, 2), "mixed_kinds"),
        (put_integer(wire, len(wire) - 26, 8, 17), "length_mismatch"),
    ]:
        with pytest.raises(FrameError) as failure:
            decode(Operation.WRITE, [mutation])
        assert failure.value.code == code
    for records, more in [
        (page.records, True),
        ((page.records[0], page.records[0]), False),
        ((page.records[0], INPUTS["selected_layout"]), False),
        ((Record(page.records[0].key, b""),), False),
    ]:
        with pytest.raises(FrameError):
            encode_page(Operation.WRITE, records, more)

    by_key = {record.key: record.payload for record in page.records}
    members = [(key, len(payload)) for key, payload in by_key.items()]
    encoded = stream_page(Operation.WRITE, members, by_key.__getitem__)
    members.reverse()
    assert b"".join(encoded) == wire
    with pytest.raises(FrameError, match="Blob changed"):
        b"".join(stream_page(Operation.WRITE, members, lambda _: b"bad"))


def test_record_limit_and_seeded_arbitrary_chunking():
    keys = key_list(513)
    records = tuple(Record(key, bytes(range(index % 255 + 1))) for index, key in enumerate(keys))
    page = encode_page(Operation.WRITE, records[:512])
    raw = b"".join(page)
    assert decode(Operation.WRITE, [raw]).records == records[:512]
    rng = random.Random(173)
    splits = [0, *sorted(rng.sample(range(1, len(raw)), 1100)), len(raw)]
    parts = (memoryview(raw)[lo:hi] for lo, hi in pairwise(splits))
    assert decode(Operation.WRITE, parts).records == records[:512]
    with pytest.raises(LimitError, match="too many records"):
        encode_page(Operation.WRITE, records)
    with pytest.raises(LimitError, match="too many records"):
        decode(Operation.WRITE, [put_integer(raw[:16], 6, 2, 513)])


def test_exact_hard_page_limit_and_peak_decoder_allocation():
    key, = key_list(1)
    slab = bytes(64 * 1024)
    ceiling = PROTOCOL_LIMITS.max_body_bytes
    size = ceiling - 57
    header = bytes.fromhex("5443423101000001") + (ceiling - 16).to_bytes(8, "big")
    member = b"\x03" + bytes(32) + size.to_bytes(8, "big")
    budget = ByteBudget()
    with pytest.raises(LimitError, match="too large"):
        decode(Operation.READ, [put_integer(header, 8, 8, ceiling - 15)], [key], budget=budget)
    assert budget.used == 0
    blocks, last = divmod(size, len(slab))

    tracemalloc.start()
    try:
        with PageReader(Operation.READ, expected=[key], budget=budget) as reader:
            reader.feed(header + member)
            for _ in range(blocks):
                reader.feed(slab)
            reader.feed(memoryview(slab)[:last])
            payload = reader.finish().records[0].payload
            assert len(payload) == size
            assert budget.used == size
            _, peak = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()
    assert budget.used == 0
    assert peak <= size * 1.2, peak
    print(f"64 MiB body; decoder allocation peak {peak:,} bytes with {len(slab):,}-byte slabs")
    chunks = iter(encode_page(Operation.READ, [Record(key, payload)]))
    assert next(chunks) == header + member
    assert next(chunks) is payload
    with pytest.raises(LimitError, match="too large"):
        stream_page(Operation.READ, [(key, size + 1)], lambda _: pytest.fail("loaded payload"))


def test_credits_release_on_capacity_failure_and_cancellation():
    data, _, keys = vector("structural_only")
    budget = ByteBudget(capacity=2)
    with (
        pytest.raises(RuntimeError, match="cancel"),
        PageReader(Operation.READ, expected=keys, budget=budget) as reader,
    ):
        reader.feed(data[:-1])
        assert budget.used == 3
        with pytest.raises(CapacityError):
            decode(Operation.READ, [data], keys, budget=budget)
        assert budget.used == 3
        raise RuntimeError("cancel")
    assert budget.used == 0
    decode(Operation.READ, [data], keys, budget=budget)
    assert budget.used == 0


def test_shared_budget_rejects_oversized_multi_record_page():
    keys = key_list(2)
    records = tuple(Record(key, b"1234567") for key in keys)
    budget = ByteBudget(capacity=8)
    with pytest.raises(CapacityError):
        decode(Operation.WRITE, encode_page(Operation.WRITE, records), budget=budget)
    assert budget.used == 0

    single = (Record(keys[0], b"123456789"),)
    with PageReader(Operation.WRITE, budget=budget) as reader:
        for part in encode_page(Operation.WRITE, single):
            reader.feed(part)
        assert reader.finish().records == single
        assert budget.used == 9
        with pytest.raises(CapacityError):
            decode(Operation.WRITE, encode_page(Operation.WRITE, records[1:]), budget=budget)
        assert budget.used == 9
    assert budget.used == 0
    assert decode(
        Operation.WRITE, encode_page(Operation.WRITE, records[1:]), budget=budget
    ).records == records[1:]
    assert budget.used == 0


def test_default_reader_budget_rejects_oversized_multi_record_page_before_payload():
    length = MAX_IN_FLIGHT_BYTES // 2 + 1
    remaining = page_bytes([length, length]) - 16
    header = b"TCB1\x02\x00\x00\x02" + remaining.to_bytes(8, "big")
    member_header = b"\x03" + bytes(32) + length.to_bytes(8, "big")
    with pytest.raises(CapacityError):
        decode(Operation.WRITE, [header + member_header])


def test_key_namespace_and_probe_round_trip():
    hex_id = "ab" * 32
    keys = tuple(Key(kind, hex_id) for kind in ("object", "layout", "chunk"))
    for key in keys:
        assert key.backend_key == f"{key.kind}s/ab/{hex_id}"
        assert Key.from_backend_key(key.backend_key) == key
    for value in (f"objects/ac/{hex_id}", f"object/ab/{hex_id}", f"objects/AB/{hex_id}"):
        with pytest.raises(ControlError):
            Key.from_backend_key(value)
    for value in (hex_id.upper(), hex_id + "\n", " " + hex_id, b"a" * 64, 10):
        with pytest.raises(ControlError):
            Key("object", value)

    assert parse_probe_request(encode_probe_request(keys)) == keys
    assert parse_read_request(encode_read_request(keys)) == keys
    assert parse_probe(encode_probe([True, False, True]), keys) == (True, False, True)
    limits = Limits(max_control_bytes=100)
    assert len(encode_probe_request(keys[:1], limits)) == limits.max_control_bytes
    with pytest.raises(LimitError, match="too large"):
        encode_probe_request(keys, limits)

    row = [keys[0].kind, keys[0].hex]
    with pytest.raises(ControlError) as failure:
        parse_probe_request(json.dumps({"version": 1, "keys": [row, row]}).encode("utf-8"))
    assert (failure.value.code, failure.value.index) == ("duplicate_key", 1)


@pytest.mark.parametrize(
    "body",
    [
        b'{"version":true,"keys":[]}',
        b'{"version":1.0,"keys":[]}',
        b'{"version":1e0,"keys":[]}',
        b'{"version":2,"keys":[]}',
        b'{"version":1,"keys":[],"k\\u0065ys":[]}',
        b'{"version":1,"keys":[],"unknown":0}',
        b'{"version":1,"keys":[]}',
        b'{"version":1,"keys":[["chunk"]]}',
        b'{"version":1,"keys":[["chunk",false]]}',
        b'{"version":1,"keys":[["chunks","abc"]]}',
        b'{"version":1,"keys":[{"hash":"abc","hash":"def"}]}',
        b'{"version":1,"keys":[["chunk",NaN]]}',
        b'{"version":1,"keys":[["chunk","\\ud800"]]}',
        b'{"version":1,"keys":[["chunk","' + b'\xff' + b'"]]}',
        b'\xef\xbb\xbf{"version":1,"keys":[]}',
        b'[' * 20_000 + b']' * 20_000,
        b"",
    ],
)
def test_invalid_request_control_frames(body):
    with pytest.raises(ControlError):
        parse_probe_request(body)


def test_control_byte_and_count_boundaries():
    keys = key_list(2049)
    body = encode_probe_request(keys[:-1])
    assert parse_probe_request(body) == keys[:-1]
    oversized = body[:-2] + b',"bad"]}'
    with pytest.raises(LimitError, match="too many"):
        parse_probe_request(oversized)
    with pytest.raises(LimitError, match="too many"):
        encode_probe_request(keys)
    read_request = encode_read_request(keys[:512])
    assert parse_read_request(read_request) == keys[:512]
    with pytest.raises(LimitError, match="too many"):
        parse_read_request(encode_probe_request(keys[:513]))

    body = encode_probe_request(keys[:1]).ljust(PROTOCOL_LIMITS.max_control_bytes)
    reader = ControlBody()
    reader.feed(body[:11])
    reader.feed(body[11:])
    assert parse_probe_request(reader.finish()) == keys[:1]
    with pytest.raises(LimitError, match="too large"):
        parse_probe_request(body + b"\xff")
    reader = ControlBody()
    reader.feed(body)
    with pytest.raises(LimitError, match="too large"):
        reader.feed(b" ")
    with pytest.raises(ControlError, match="closed"):
        reader.finish()


def test_responses_match_positions_and_write_control_ceiling():
    keys = key_list(2)
    expected = (Outcome.STORED, Outcome.IDENTICAL)
    assert encode_outcomes(expected) == b'{"version":1,"outcomes":["stored","identical"]}'
    assert parse_outcomes(encode_outcomes(expected), keys) == expected
    with pytest.raises(ControlError, match="do not match"):
        parse_outcomes(encode_outcomes(expected), keys[:1])
    with pytest.raises(ControlError) as failure:
        parse_outcomes(b'{"version":1,"outcomes":["stored","conflict"]}', keys)
    assert failure.value.index == 1
    for body in [
        b'{"version":1,"present":[true]}',
        b'{"version":1,"present":[false,1]}',
        b'{"version":1,"present":[{"index":0,"value":false},{"index":0,"value":true}]}',
        b'{"version":1,"present":[false,false],"present":[true,true]}',
    ]:
        with pytest.raises(ControlError):
            parse_probe(body, keys)
    with pytest.raises(LimitError):
        encode_probe([True] * 2049)

    limits = Limits(max_control_bytes=110)
    assert limits.max_write_records == 7
    outcomes = (Outcome.IDENTICAL,) * limits.max_write_records
    assert len(encode_outcomes(outcomes, limits)) == limits.max_control_bytes
    assert parse_outcomes(encode_outcomes(outcomes, limits), key_list(7), limits) == outcomes
    with pytest.raises(LimitError):
        encode_page(Operation.WRITE, [Record(key, b"x") for key in key_list(8)], limits=limits)


def test_negotiation_preserves_independent_capabilities_and_uses_minima():
    assert negotiate({}).limits is None
    assert negotiate({"capabilities": ["tags-v1", "unrelated"]}).limits is None
    advertised = PROTOCOL_LIMITS.advertisement()
    advertised.update(max_probe_keys=5000, max_records=20, max_parallel=10)
    result = negotiate({"capabilities": [PROBE, "unrelated"], "batch_v1": advertised})
    assert result.probe and not (result.read or result.write or result.subset)
    assert result.limits == Limits(max_records=20)
    result = negotiate(
        {"capabilities": [PROBE, READ, WRITE, SUBSET], "batch_v1": advertised},
        Limits(max_body_bytes=8192, max_parallel=1),
    )
    assert result.probe and result.read and result.write and result.subset
    assert result.limits == Limits(max_records=20, max_body_bytes=8192, max_parallel=1)


@pytest.mark.parametrize(
    "patch",
    [
        {"max_probe_keys": 0},
        {"max_records": True},
        {"max_records": 100.0},
        {"max_parallel": "2"},
        {"max_control_bytes": 99},
        {"max_body_bytes": 57},
        {"unknown": 123},
    ],
)
def test_reject_invalid_advertised_limits(patch):
    advertised = PROTOCOL_LIMITS.advertisement() | patch
    with pytest.raises(NegotiationError, match="limit"):
        negotiate({"capabilities": [READ], "batch_v1": advertised})


def test_reject_missing_or_contradictory_capabilities():
    limits = PROTOCOL_LIMITS.advertisement()
    for info in [
        {"capabilities": [READ]},
        {"capabilities": [PROBE, SUBSET], "batch_v1": limits},
        {"capabilities": READ, "batch_v1": limits},
        {"capabilities": [READ, 2], "batch_v1": limits},
        {"batch_v1": {"max_parallel": 1}},
    ]:
        with pytest.raises(NegotiationError):
            negotiate(info)
