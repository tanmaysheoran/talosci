import pytest
from plugin_support import Distributions


@pytest.fixture
def distributions(tmp_path_factory, monkeypatch):
    return Distributions(tmp_path_factory.mktemp("distributions"), monkeypatch)


@pytest.fixture
def fixture_plugin(distributions):
    return distributions.install_fixture()
