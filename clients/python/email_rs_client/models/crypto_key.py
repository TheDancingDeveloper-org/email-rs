from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field

from ..models.crypto_key_kind import CryptoKeyKind, check_crypto_key_kind
from ..models.signature_protocol import SignatureProtocol, check_signature_protocol
from ..types import UNSET, Unset

T = TypeVar("T", bound="CryptoKey")


@_attrs_define
class CryptoKey:
    """A stored signing/encryption key. Never carries private key material.

    Attributes:
        created_at (str):
        email (str): Lower-case address the key or certificate belongs to.
        fingerprint (str): OpenPGP fingerprint, or the S/MIME certificate serial number.
        has_private_key (bool):
        id (str):
        kind (CryptoKeyKind): Kind of material held by a stored cryptographic key entry.
        protocol (SignatureProtocol): Signature scheme of a `multipart/signed` message (RFC 1847).
        account_id (None | str | Unset):
        name (None | str | Unset):
    """

    created_at: str
    email: str
    fingerprint: str
    has_private_key: bool
    id: str
    kind: CryptoKeyKind
    protocol: SignatureProtocol
    account_id: None | str | Unset = UNSET
    name: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        created_at = self.created_at

        email = self.email

        fingerprint = self.fingerprint

        has_private_key = self.has_private_key

        id = self.id

        kind: str = self.kind

        protocol: str = self.protocol

        account_id: None | str | Unset
        if isinstance(self.account_id, Unset):
            account_id = UNSET
        else:
            account_id = self.account_id

        name: None | str | Unset
        if isinstance(self.name, Unset):
            name = UNSET
        else:
            name = self.name

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "createdAt": created_at,
                "email": email,
                "fingerprint": fingerprint,
                "hasPrivateKey": has_private_key,
                "id": id,
                "kind": kind,
                "protocol": protocol,
            }
        )
        if account_id is not UNSET:
            field_dict["accountId"] = account_id
        if name is not UNSET:
            field_dict["name"] = name

        return field_dict

    @classmethod
    def from_dict(cls: type[T], src_dict: Mapping[str, Any]) -> T:
        d = dict(src_dict)
        created_at = d.pop("createdAt")

        email = d.pop("email")

        fingerprint = d.pop("fingerprint")

        has_private_key = d.pop("hasPrivateKey")

        id = d.pop("id")

        kind = check_crypto_key_kind(d.pop("kind"))

        protocol = check_signature_protocol(d.pop("protocol"))

        def _parse_account_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        account_id = _parse_account_id(d.pop("accountId", UNSET))

        def _parse_name(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        name = _parse_name(d.pop("name", UNSET))

        crypto_key = cls(
            created_at=created_at,
            email=email,
            fingerprint=fingerprint,
            has_private_key=has_private_key,
            id=id,
            kind=kind,
            protocol=protocol,
            account_id=account_id,
            name=name,
        )

        crypto_key.additional_properties = d
        return crypto_key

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
