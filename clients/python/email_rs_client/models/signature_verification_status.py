from typing import Literal

SignatureVerificationStatus = Literal["error", "invalid", "unknown_key", "unsigned", "valid"]

SIGNATURE_VERIFICATION_STATUS_VALUES: set[SignatureVerificationStatus] = {
    "error",
    "invalid",
    "unknown_key",
    "unsigned",
    "valid",
}


def check_signature_verification_status(value: str) -> SignatureVerificationStatus:
    if value in SIGNATURE_VERIFICATION_STATUS_VALUES:
        return value
    raise TypeError(f"Unexpected value {value!r}. Expected one of {SIGNATURE_VERIFICATION_STATUS_VALUES!r}")
