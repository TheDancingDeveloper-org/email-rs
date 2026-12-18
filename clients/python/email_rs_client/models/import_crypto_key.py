from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field

from ..models.signature_protocol import SignatureProtocol, check_signature_protocol
from ..types import UNSET, Unset

T = TypeVar("T", bound="ImportCryptoKey")


@_attrs_define
class ImportCryptoKey:
    """Import an OpenPGP key or S/MIME certificate (with optional private key).

    Attributes:
        data (str): Armored OpenPGP public or secret key, or a PEM certificate (an S/MIME
            PEM may also carry the unencrypted PKCS#8 private key).
        protocol (SignatureProtocol): Signature scheme of a `multipart/signed` message (RFC 1847).
        account_id (None | str | Unset):
        email (None | str | Unset): Override the address taken from the key's user ID or certificate.
        private_key (None | str | Unset): S/MIME unencrypted PKCS#8 private key in PEM, when not in `data`.
    """

    data: str
    protocol: SignatureProtocol
    account_id: None | str | Unset = UNSET
    email: None | str | Unset = UNSET
    private_key: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        data = self.data

        protocol: str = self.protocol

        account_id: None | str | Unset
        if isinstance(self.account_id, Unset):
            account_id = UNSET
        else:
            account_id = self.account_id

        email: None | str | Unset
        if isinstance(self.email, Unset):
            email = UNSET
        else:
            email = self.email

        private_key: None | str | Unset
        if isinstance(self.private_key, Unset):
            private_key = UNSET
        else:
            private_key = self.private_key

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "data": data,
                "protocol": protocol,
            }
        )
        if account_id is not UNSET:
            field_dict["accountId"] = account_id
        if email is not UNSET:
            field_dict["email"] = email
        if private_key is not UNSET:
            field_dict["privateKey"] = private_key

        return field_dict

    @classmethod
    def from_dict(cls: type[T], src_dict: Mapping[str, Any]) -> T:
        d = dict(src_dict)
        data = d.pop("data")

        protocol = check_signature_protocol(d.pop("protocol"))

        def _parse_account_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        account_id = _parse_account_id(d.pop("accountId", UNSET))

        def _parse_email(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        email = _parse_email(d.pop("email", UNSET))

        def _parse_private_key(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        private_key = _parse_private_key(d.pop("privateKey", UNSET))

        import_crypto_key = cls(
            data=data,
            protocol=protocol,
            account_id=account_id,
            email=email,
            private_key=private_key,
        )

        import_crypto_key.additional_properties = d
        return import_crypto_key

    @property
    def additional_keys(self) -> list[str]:
        return list(self.additional_properties.keys())

    def __getitem__(self, key: str) -> Any:
        return self.additional_properties[key]

    def __setitem__(self, key: str, value: Any) -> None:
        self.additional_properties[key] = value

    def __delitem__(self, key: str) -> None:
        del self.additional_properties[key]

    def __contains__(self, key: str) -> bool:
        return key in self.additional_properties
