import pytest
from talos_ci.server import transfer_api, transfer_limits
from test_batch_server import _chunk, _hosted, _import, _page, _read


@pytest.mark.parametrize("refusals", [0, 1, 3])
def test_pages_reserve_memory_before_loading_and_wait_when_it_is_full(
    tmp_path, monkeypatch, refusals
):
    _, client, repo = _hosted(tmp_path)
    record = _chunk(b"held back")
    _import(repo, record)
    gate = transfer_limits.gate
    reserve, load = gate.try_reserve, transfer_api.load_page
    events = []

    def crowded(slot, size):
        granted = len(events) >= refusals and reserve(slot, size)
        events.append(granted)
        return granted

    def loading(*args):
        assert events[-1] and gate.usage[1] > 0
        events.append("load")
        return load(*args)

    monkeypatch.setattr(gate, "try_reserve", crowded)
    monkeypatch.setattr(transfer_api, "load_page", loading)
    assert _page(_read(client, [record.key]), [record.key]).records == (record,)
    assert events == [*[False] * refusals, True, "load"]
    assert gate.usage == (0, 0, 0)
