import pytest
from fastapi.testclient import TestClient

SECRET = "x" * 48


@pytest.fixture
def client(monkeypatch: pytest.MonkeyPatch) -> TestClient:
    monkeypatch.setenv("INTELLIGENCE_INTERNAL_SECRET", SECRET)
    monkeypatch.setenv("INTELLIGENCE_ENV", "test")
    from app.config import get_settings
    from app.main import create_app

    get_settings.cache_clear()
    return TestClient(create_app())
