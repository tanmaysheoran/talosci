import talos_ci


def test_rust_pyo3_roundtrip() -> None:
    assert talos_ci.core_version() == "0.2.0"
    assert (
        talos_ci.blake3_hex(b"")
        == "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    )
    assert len(talos_ci.blake3_hex(b"talosci-rear-wing")) == 64
