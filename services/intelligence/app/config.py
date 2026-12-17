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

    @field_validator("internal_secret")
    @classmethod
    def _not_placeholder(cls, v: SecretStr) -> SecretStr:
        if v.get_secret_value().lower().startswith(("change-me", "changeme")):
            raise ValueError("INTELLIGENCE_INTERNAL_SECRET must be set to a real random value")
        return v


@lru_cache
def get_settings() -> Settings:
    return Settings()  # type: ignore[call-arg]
