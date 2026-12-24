import json
import subprocess
import sys
from collections import deque
from datetime import UTC, datetime, timedelta
from email.utils import format_datetime
from pathlib import Path

import httpx
import pytest
from talos_ci.remote.batch_http import (
    MAX_BLOB_BYTES,
    MAX_METADATA_BYTES,
    BatchHttpError,
    BatchUnavailable,
    ImmutableConflict,
    MissingContent,
    TransferCancelled,
    TransferPolicy,
    TransferTimeout,
    TransferUnavailable,
    WriteUncertain,
    open_batch,
)
from talos_ci.remote.frames import MEDIA_TYPE, Operation, Record, encode_page
from talos_ci.remote.http import HttpRemoteBackend
from talos_ci.remote.negotiation import (
    PROBE,
    PROTOCOL_LIMITS,
    READ,
    WRITE,
    CapacityError,
    ControlError,
    FrameError,
    Key,
    LimitError,
    Limits,
    NegotiationError,
    Outcome,
    encode_outcomes,
    encode_probe,
    encode_read_request,
    parse_probe_request,
    parse_read_request,
)
from talos_ci.remote.scheduling import TransferControl, retry_after_seconds

FIXTURES = Path(__file__).parent / "fixtures" / "transfer_v1"
MANIFEST = json.loads((FIXTURES / "manifest.json").read_text())
INPUTS = {
    name: Record(Key(row["kind"], row["key"]), bytes.fromhex(row["payload_hex"]))
    for name, row in MANIFEST["inputs"].items()
}
TOKEN = "private-token-value"
BASE = "https://talos.test/v1/repos/project"
FAST = TransferPolicy(backoff_seconds=0.001, backoff_ceiling_seconds=0.002)


class Body(httpx.SyncByteStream):
    def __init__(self, parts, error=None):
        self.parts = parts
        self.error = error

    def __iter__(self):
        yield from self.parts
        if self.error is not None:
            raise self.error


class Server:
    def __init__(self, *replies):
        self.replies = deque(replies)
        self.requests = []
        self.client = httpx.Client(transport=httpx.MockTransport(self.handle))
        self.backend = HttpRemoteBackend(
            "https://talos.test/project", token=TOKEN, client=self.client
        )

    def handle(self, request):
        self.requests.append(request)
        reply = self.replies.popleft()
        if isinstance(reply, Exception):
            raise reply
        return reply(request) if callable(reply) else reply

    @property
    def paths(self):
        return [str(request.url).removeprefix(BASE).lstrip("/") for request in self.requests]


def reply(body, media="application/json", status=200, error=None, **headers):
    parts = [body] if isinstance(body, bytes) else body
    headers = {name.replace("_", "-"): value for name, value in headers.items()}
    return httpx.Response(
        status, stream=Body(parts, error), headers={"Content-Type": media, **headers}
    )


def metadata(limits=PROTOCOL_LIMITS, capabilities=(PROBE, READ, WRITE)):
    value = {"capabilities": list(capabilities), "batch_v1": limits.advertisement()}
    return reply(json.dumps(value).encode())


def failure(status, detail=None, **headers):
    return reply(json.dumps({"detail": detail}).encode(), status=status, **headers)


def coded(status, code, index=0):
    return failure(status, {"code": code, "index": index})


def connect(*replies, limits=PROTOCOL_LIMITS, policy=FAST, **options):
    server = Server(metadata(limits, **options), *replies)
    return server, open_batch(server.backend, required=True, policy=policy)


def wire(name):
    return bytes.fromhex((FIXTURES / MANIFEST["pages"][name]["file"]).read_text())


def requested(name):
    return tuple(INPUTS[item].key for item in MANIFEST["pages"][name]["request"])


def key_list(count):
    return tuple(Key("chunk", f"{index:064x}") for index in range(count))


def page(*records, more=False):
    return b"".join(encode_page(Operation.READ, records, more))


def test_batch_modules_load_only_on_request():
    script = """
import sys
from talos_ci.remote.http import HttpRemoteBackend
assert HttpRemoteBackend.batch
assert "talos_ci.remote.batch_http" not in sys.modules
assert "talos_ci.remote.scheduling" not in sys.modules
"""
    result = subprocess.run(
        [sys.executable, "-c", script], capture_output=True, text=True, check=False
    )
    assert result.returncode == 0, result.stderr


def test_old_server_and_request_only_client_select_legacy():
    old = {"capabilities": ["tags-v1", "future-v9"], "default_branch": "main"}
    server = Server(*(reply(json.dumps(old).encode()) for _ in range(2)))
    assert server.backend.batch() is None
    with pytest.raises(BatchUnavailable):
        server.backend.batch(required=True)
    assert server.paths == ["", ""]

    client = type("Legacy", (), {"request": lambda *_a, **_k: pytest.fail("sent a request")})()
    backend = HttpRemoteBackend("https://talos.test/project", token=TOKEN, client=client)
    assert backend.batch() is None
    with pytest.raises(BatchUnavailable):
        backend.batch(required=True)
    backend.close()


def test_discovery_is_shared_and_caller_client_stays_open():
    server = Server(metadata(capabilities=(PROBE,)), metadata(), httpx.Response(200, content=b"x"))
    batch = server.backend.batch(required=True)
    assert server.backend.batch() is batch
    assert batch.metadata["capabilities"] == [PROBE]
    assert len(server.requests) == 1
    with pytest.raises(BatchUnavailable):
        batch.read_pages(key_list(1))
    with pytest.raises(BatchUnavailable):
        batch.write_page([INPUTS["artifact"]])
    batch.close()
    assert server.backend.batch() is not batch
    server.backend.close()
    assert not server.client.is_closed
    assert server.backend.get(INPUTS["artifact"].key.backend_key) == b"x"


def test_owned_client_closes_with_active_batch():
    server = Server(metadata())
    server.backend.owns_client = True
    batch = server.backend.batch()
    server.backend.close()
    assert batch.closed and server.client.is_closed


@pytest.mark.parametrize(
    ("answer", "error"),
    [
        (lambda: reply(b"", status=302, Location="https://elsewhere.test/"), BatchHttpError),
        (lambda: failure(401, "Sign in"), BatchHttpError),
        (lambda: failure(403, "Denied"), BatchHttpError),
        (lambda: failure(404, "Unknown project"), BatchHttpError),
        (lambda: reply(b"{}", media="text/html"), ControlError),
        (lambda: reply(b"{}", Content_Encoding="gzip"), ControlError),
        (lambda: reply(b"not json"), ControlError),
        (lambda: reply(b"[]"), NegotiationError),
        (lambda: reply(json.dumps({"capabilities": [READ]}).encode()), NegotiationError),
        (lambda: reply(b"{}", Content_Length=str(MAX_METADATA_BYTES + 1)), LimitError),
        (lambda: reply(b" " * 2**20 for _ in range(5)), LimitError),
    ],
)
def test_broken_discovery_never_falls_back(answer, error):
    response = answer()
    server = Server(response)
    with pytest.raises(error):
        server.backend.batch()
    assert server.paths == [""]
    assert response.is_closed


def test_probe_splits_by_count_and_bytes_in_order():
    def answer(request):
        keys = parse_probe_request(request.content)
        sizes.append((len(keys), len(request.content)))
        return reply(encode_probe([int(key.hex, 16) % 3 == 0 for key in keys]))

    keys = key_list(10)
    for limits, counts in [
        (Limits(max_probe_keys=4), [4, 4, 2]),
        (Limits(max_control_bytes=253), [3, 3, 3, 1]),
        (Limits(max_control_bytes=252), [2, 2, 2, 2, 2]),
    ]:
        sizes = []
        server, batch = connect(*[answer] * len(counts), limits=limits)
        assert batch.probe(keys) == [index % 3 == 0 for index in range(10)]
        assert [count for count, _ in sizes] == counts
        assert all(size <= limits.max_control_bytes for _, size in sizes)
        assert set(server.paths[1:]) == {"transfer/probe"}
    request = server.requests[-1]
    assert request.headers["Authorization"] == f"Bearer {TOKEN}"
    assert request.headers["Accept-Encoding"] == "identity"
    assert request.headers["Content-Type"] == "application/json"


def test_invalid_key_sets_fail_before_transport():
    server, batch = connect()
    assert batch.probe([]) == []
    assert list(batch.read_pages([])) == []
    key = INPUTS["artifact"].key
    for call in (batch.probe, batch.read_pages):
        with pytest.raises(ControlError) as error:
            call([key, key])
        assert (error.value.code, error.value.index) == ("duplicate_key", 1)
        with pytest.raises(TypeError):
            call(["objects/not-a-key"])
    assert len(server.requests) == 1


@pytest.mark.parametrize(
    "body",
    [
        b'{"version":1,"present":[true]}',
        b'{"version":1,"present":[true,1]}',
        b'{"version":2,"present":[true,false]}',
        b'{"version":1,"present":[true,false],"present":[true,true]}',
    ],
)
def test_malformed_probe_is_not_retried(body):
    server, batch = connect(reply(body))
    with pytest.raises(ControlError):
        batch.probe(key_list(2))
    assert len(server.requests) == 2


def test_read_continues_exact_suffix_at_every_partition():
    keys = requested("continuation")
    first, tail = wire("continuation"), wire("continuation_tail")
    for split in range(0, len(first) + 1, 7):
        head = reply([first[:split], b"", first[split:]], MEDIA_TYPE)
        end = reply((bytes([octet]) for octet in tail), MEDIA_TYPE)
        server, batch = connect(head, end)
        pages = batch.read_pages(keys)
        one = next(pages)
        assert one.more and [record.key for record in one.records] == list(keys[:2])
        assert batch.bytes_in_flight == sum(len(record.payload) for record in one.records)
        assert head.is_closed and len(server.requests) == 2
        two = next(pages)
        assert two.records == (INPUTS["encoded_chunk"],) and not two.more
        assert next(pages, None) is None
        assert batch.bytes_in_flight == 0
        assert [parse_read_request(request.content) for request in server.requests[1:]] == [
            keys,
            keys[2:],
        ]


def test_read_requests_split_by_record_limit():
    records = tuple(Record(key, b"x") for key in key_list(5))
    server, batch = connect(
        *(reply(page(*records[at : at + 2]), MEDIA_TYPE) for at in (0, 2, 4)),
        limits=Limits(max_records=2),
    )
    pages = batch.read_pages([record.key for record in records])
    assert [record for item in pages for record in item.records] == list(records)
    assert len(server.requests) == 4


@pytest.mark.parametrize(
    ("change", "code"),
    [
        (lambda data: reply(data + b"x", MEDIA_TYPE), "trailing_data"),
        (lambda data: reply(data[:5] + b"\1" + data[6:], MEDIA_TYPE), "more_mismatch"),
        (lambda data: reply(data[:16] + b"\2" + data[17:], MEDIA_TYPE), "unexpected_key"),
        (lambda data: reply(data, "application/octet-stream"), "invalid_media_type"),
        (lambda data: reply(data, MEDIA_TYPE, Content_Encoding="gzip"), "invalid_encoding"),
    ],
)
def test_invalid_read_page_fails_once_and_releases(change, code):
    response = change(wire("read"))
    server, batch = connect(response)
    with pytest.raises((FrameError, ControlError)) as error:
        next(batch.read_pages(requested("read")))
    assert error.value.code == code
    assert response.is_closed and batch.bytes_in_flight == 0
    assert len(server.requests) == 2


@pytest.mark.parametrize(
    "first",
    [
        lambda data: failure(429, "Busy", Retry_After="0"),
        lambda data: reply(b"<html>", "text/html", status=502),
        lambda data: failure(503),
        lambda data: failure(504),
        lambda data: reply(data[:-1], MEDIA_TYPE),
        lambda data: reply(data[:70], MEDIA_TYPE, error=httpx.ReadError("reset")),
        lambda data: httpx.ReadTimeout("slow"),
        lambda data: httpx.ConnectError("refused"),
        lambda data: httpx.RemoteProtocolError("closed"),
    ],
)
def test_transient_read_restarts_whole_page(first):
    data = wire("read")
    server, batch = connect(first(data), reply(data, MEDIA_TYPE))
    only, = batch.read_pages(requested("read"))
    assert len(only.records) == 3
    assert server.requests[1].content == server.requests[2].content
    assert batch.bytes_in_flight == 0


def test_retry_bounds_and_original_failure():
    server, batch = connect(*(failure(503, f"attempt {index}") for index in range(3)))
    with pytest.raises(BatchHttpError, match="attempt 2"):
        batch.probe(key_list(1))
    assert len(server.requests) == 4

    server, batch = connect(*(httpx.ReadTimeout("slow") for _ in range(3)))
    with pytest.raises(TransferUnavailable) as error:
        batch.probe(key_list(1))
    assert isinstance(error.value.__cause__, httpx.ReadTimeout)
    assert len(server.requests) == 4

    server, batch = connect(failure(429, "Busy", Retry_After="3600"))
    with pytest.raises(BatchHttpError) as error:
        batch.probe(key_list(1))
    assert error.value.retry_after == 3600
    assert len(server.requests) == 2


@pytest.mark.parametrize("status", [307, 400, 401, 403, 404, 405, 409, 413, 415, 422, 500])
def test_permanent_status_has_no_retry_or_fallback(status):
    body = b"<html>" + b"x" * 20_000
    answers = [
        reply(body, "text/html", status=status, Location="https://other.test/") for _ in range(2)
    ]
    server, batch = connect(*answers)
    with pytest.raises(BatchHttpError) as error:
        next(batch.read_pages(key_list(2)))
    assert type(error.value) is BatchHttpError
    assert (error.value.status_code, error.value.code) == (status, None)
    with pytest.raises(BatchHttpError):
        batch.probe(key_list(1))
    assert server.paths == ["", "transfer/read", "transfer/probe"]


def test_coded_missing_and_invalid_error_positions():
    keys = key_list(3)
    server, batch = connect(
        coded(404, "missing", 1),
        coded(404, "missing", True),
        coded(413, "single_required", 1),
        coded(404, "missing", 0),
    )
    with pytest.raises(MissingContent) as error:
        next(batch.read_pages(keys))
    assert (error.value.index, error.value.key) == (1, keys[1])
    with pytest.raises(MissingContent) as error:
        next(batch.read_pages(keys))
    assert error.value.index is None and error.value.key is None
    with pytest.raises(BatchHttpError) as error:
        next(batch.read_pages(keys))
    assert type(error.value) is BatchHttpError
    with pytest.raises(BatchHttpError) as error:
        batch.probe(keys)
    assert type(error.value) is BatchHttpError
    assert len(server.requests) == 5


def test_single_required_uses_one_original_get_then_suffix():
    records = [INPUTS["artifact"], INPUTS["other_chunk"]]
    keys = [record.key for record in records]
    blob = records[0].payload
    server, batch = connect(
        coded(413, "single_required"),
        failure(503),
        reply(blob, "application/octet-stream", Content_Length=str(len(blob))),
        reply(wire("singleton"), MEDIA_TYPE),
    )
    pages = batch.read_pages(keys)
    assert next(pages).records == (records[0],)
    assert batch.bytes_in_flight == len(blob)
    assert next(pages).records == (records[1],)
    assert next(pages, None) is None and batch.bytes_in_flight == 0
    single = f"objects/{keys[0].hex}"
    assert server.paths[1:] == ["transfer/read", single, single, "transfer/read"]
    assert server.requests[-1].content == encode_read_request(keys[1:])


@pytest.mark.parametrize(
    ("answer", "error"),
    [
        (lambda: failure(404, "Blob not found"), FileNotFoundError),
        (lambda: reply(b"", Content_Length="0"), FrameError),
        (lambda: reply(b"x", Content_Length=str(MAX_BLOB_BYTES + 1)), LimitError),
        (lambda: reply(b"xy", Content_Length="1"), LimitError),
        (lambda: reply([]), FrameError),
    ],
)
def test_singleton_failure_is_bounded(answer, error):
    server, batch = connect(coded(413, "single_required"), answer())
    with pytest.raises(error):
        next(batch.read_pages(key_list(1)))
    assert batch.bytes_in_flight == 0
    assert len(server.requests) == 3


def test_write_streams_pinned_page_and_preserves_outcomes():
    outcomes = (Outcome.STORED, Outcome.IDENTICAL)
    server, batch = connect(reply(encode_outcomes(outcomes)))
    assert batch.write_page([INPUTS["encoded_chunk"], INPUTS["other_chunk"]]) == outcomes
    request = server.requests[-1]
    assert request.content == wire("write_chunks")
    assert request.headers["Content-Length"] == str(len(request.content))
    assert "Transfer-Encoding" not in request.headers
    assert request.headers["Content-Type"] == MEDIA_TYPE
    assert batch.bytes_in_flight == 0


def test_write_limits_fail_before_transport():
    records = [Record(key, b"x" * 60) for key in key_list(3)]
    server, batch = connect(limits=Limits(max_body_bytes=100, max_records=2))
    for selected, code in [(records[:1], "single_required"), (records, "too_many_records")]:
        with pytest.raises(LimitError) as error:
            batch.write_page(selected)
        assert error.value.code == code
    with pytest.raises(FrameError):
        batch.write_page([])
    assert len(server.requests) == 1


@pytest.mark.parametrize(
    ("answer", "error"),
    [
        (lambda: httpx.ReadTimeout("lost reply"), WriteUncertain),
        (lambda: httpx.WriteError("reset"), WriteUncertain),
        (lambda: httpx.RemoteProtocolError("closed"), WriteUncertain),
        (lambda: reply(b'{"version":1', error=httpx.ReadError("reset")), WriteUncertain),
        (lambda: reply(b'{"version":1,"outcomes":[]}'), WriteUncertain),
        (lambda: reply(b"{}", "text/html"), WriteUncertain),
        (lambda: httpx.ConnectError("refused"), TransferUnavailable),
        (lambda: httpx.PoolTimeout("full"), TransferUnavailable),
        (lambda: failure(429, Retry_After="0"), BatchHttpError),
        (lambda: failure(503), BatchHttpError),
        (lambda: failure(504), BatchHttpError),
        (lambda: coded(409, "immutable_conflict"), ImmutableConflict),
    ],
)
def test_write_is_never_repeated(answer, error):
    server, batch = connect(answer())
    record = INPUTS["selected_layout"]
    with pytest.raises(error) as caught:
        batch.write_page([record])
    assert len(server.requests) == 2 and batch.bytes_in_flight == 0
    if error is ImmutableConflict:
        assert (caught.value.index, caught.value.key) == (0, record.key)


def test_conflict_without_position_cannot_select_a_winner():
    _, batch = connect(coded(409, "immutable_conflict", 7))
    with pytest.raises(BatchHttpError) as error:
        batch.write_page([INPUTS["selected_layout"]])
    assert type(error.value) is BatchHttpError


def test_close_and_abandoned_reads_release_credits():
    keys = requested("continuation")
    server, batch = connect(*(reply(wire("continuation"), MEDIA_TYPE) for _ in range(2)))
    abandoned = batch.read_pages(keys)
    next(abandoned)
    abandoned.close()
    assert batch.bytes_in_flight == 0
    pages = batch.read_pages(keys)
    next(pages)
    batch.close()
    batch.close()
    assert batch.bytes_in_flight == 0
    with pytest.raises(TransferCancelled):
        next(pages)
    with pytest.raises(TransferCancelled):
        batch.probe(keys)
    assert len(server.requests) == 3


def test_cancellation_and_reentry_during_active_response():
    def parts():
        with pytest.raises(CapacityError, match="already active"):
            batch.probe(key_list(1))
        yield wire("read")[:80]
        batch.close()
        yield wire("read")[80:]

    response = reply(parts(), MEDIA_TYPE)
    server, batch = connect(response)
    with pytest.raises(TransferCancelled):
        next(batch.read_pages(requested("read")))
    assert response.is_closed and batch.bytes_in_flight == 0
    assert len(server.requests) == 2


def test_transfer_deadline_backoff_and_retry_after():
    now = [100.0]
    waits = []

    def wait(delay):
        waits.append(delay)
        now[0] += delay
        return False

    policy = TransferPolicy(request_seconds=10, operation_seconds=15)
    control = TransferControl(
        policy, clock=lambda: now[0], jitter=lambda low, high: high, wait=wait
    )
    with control.exchange() as deadline:
        assert control.pause(0, None, deadline)
        assert control.pause(1, 3, deadline)
        assert waits == [0.25, 3]
        assert not control.pause(2, None, deadline)
        assert not control.pause(0, 7, deadline)
        assert not control.pause(0, 61, deadline)
        assert policy.timeouts(deadline.remaining) == (6.75, 6.75, 6.75, 6.75)
        now[0] = 110
        with pytest.raises(TransferTimeout):
            deadline.check()
    with control.exchange() as deadline:
        assert deadline.remaining == 5
    now[0] = 115
    with pytest.raises(TransferTimeout), control.exchange():
        pass

    moment = datetime(2026, 12, 24, tzinfo=UTC)
    assert retry_after_seconds(format_datetime(moment + timedelta(seconds=5)), moment) == 5
    assert retry_after_seconds(format_datetime(moment - timedelta(seconds=5)), moment) == 0
    assert retry_after_seconds("12") == 12
    for value in (None, "-1", "nan", "tomorrow", "9" * 65):
        assert retry_after_seconds(value) is None


@pytest.mark.parametrize(
    "options",
    [{"retries": 3}, {"retries": True}, {"read_seconds": 0}, {"pool_seconds": float("nan")}],
)
def test_invalid_policy_is_rejected(options):
    with pytest.raises(ValueError):
        TransferPolicy(**options)


def test_error_text_hides_credentials_and_untrusted_controls():
    _, batch = connect(
        failure(403, f"Denied\n{TOKEN}\x1b[31m"),
        httpx.LocalProtocolError(f"Illegal header value {TOKEN}"),
    )
    with pytest.raises(BatchHttpError) as error:
        batch.probe(key_list(1))
    assert TOKEN not in str(error.value)
    assert str(error.value).isprintable()
    with pytest.raises(TransferUnavailable) as error:
        batch.probe(key_list(1))
    assert TOKEN not in str(error.value) and error.value.__cause__ is None
