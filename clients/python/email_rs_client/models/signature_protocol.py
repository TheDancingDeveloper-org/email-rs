from typing import Literal

SignatureProtocol = Literal["openpgp", "smime"]

SIGNATURE_PROTOCOL_VALUES: set[SignatureProtocol] = {
    "openpgp",
    "smime",
}


def check_signature_protocol(value: str) -> SignatureProtocol:
    if value in SIGNATURE_PROTOCOL_VALUES:
        return value
    raise TypeError(f"Unexpected value {value!r}. Expected one of {SIGNATURE_PROTOCOL_VALUES!r}")
