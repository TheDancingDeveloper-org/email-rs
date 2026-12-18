from typing import Literal

CryptoKeyKind = Literal["openpgp_public", "openpgp_secret", "smime_certificate", "smime_certificate_with_key"]

CRYPTO_KEY_KIND_VALUES: set[CryptoKeyKind] = {
    "openpgp_public",
    "openpgp_secret",
    "smime_certificate",
    "smime_certificate_with_key",
}


def check_crypto_key_kind(value: str) -> CryptoKeyKind:
    if value in CRYPTO_KEY_KIND_VALUES:
        return value
    raise TypeError(f"Unexpected value {value!r}. Expected one of {CRYPTO_KEY_KIND_VALUES!r}")
