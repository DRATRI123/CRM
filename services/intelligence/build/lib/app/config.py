"""Typed configuration loaded from the environment."""

from functools import lru_cache
from typing import Literal

from pydantic import Field, SecretStr, field_validator
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_prefix="INTELLIGENCE_", env_file=None, extra="ignore")

    env: Literal["development", "test", "production"] = "development"
    # Shared secret for HMAC-signed calls from the core API. Required.
    internal_secret: SecretStr = Field(..., min_length=32)
    # Maximum accepted clock skew for signed requests, in seconds.
    signature_max_skew_secs: int = Field(300, ge=30, le=900)
    log_level: str = "INFO"
    # Core API base URL, for read-only lookups on a user's behalf (assistant).
    core_api_url: str = "http://127.0.0.1:8080"
    # Claude model and effort used by the assistant. The Anthropic credential
    # itself comes from ANTHROPIC_API_KEY (read by the SDK, never logged).
    assistant_model: str = "claude-opus-5-5"
    assistant_effort: Literal["low", "medium", "high", "xhigh", "max"] = "medium"
    # Most lookups one answer may make before it must reply.
    assistant_max_rounds: int = Field(8, ge=1, le=20)

    @field_validator("internal_secret")
    @classmethod
    def _not_placeholder(cls, v: SecretStr) -> SecretStr:
        if v.get_secret_value().lower().startswith(("change-me", "changeme")):
            raise ValueError("INTELLIGENCE_INTERNAL_SECRET must be set to a real random value")
        return v


def assistant_credentials_present() -> bool:
    """Whether an Anthropic credential is configured for the assistant."""
    import os

    return bool(os.environ.get("ANTHROPIC_API_KEY") or os.environ.get("ANTHROPIC_AUTH_TOKEN"))


@lru_cache
def get_settings() -> Settings:
    return Settings()  # type: ignore[call-arg]
