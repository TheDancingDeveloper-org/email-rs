from typing import Literal

EncryptionStatus = Literal["decrypted", "error", "missing_key", "unencrypted"]

ENCRYPTION_STATUS_VALUES: set[EncryptionStatus] = {
    "decrypted",
    "error",
    "missing_key",
    "unencrypted",
}


def check_encryption_status(value: str) -> EncryptionStatus:
    if value in ENCRYPTION_STATUS_VALUES:
        return value
    raise TypeError(f"Unexpected value {value!r}. Expected one of {ENCRYPTION_STATUS_VALUES!r}")
