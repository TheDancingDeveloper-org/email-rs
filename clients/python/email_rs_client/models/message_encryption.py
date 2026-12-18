from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field

from ..models.encryption_status import EncryptionStatus, check_encryption_status
from ..models.signature_protocol import SignatureProtocol, check_signature_protocol
from ..types import UNSET, Unset

T = TypeVar("T", bound="MessageEncryption")


@_attrs_define
class MessageEncryption:
    """Decryption result for a message.

    Attributes:
        status (EncryptionStatus): Outcome of decrypting an encrypted message (`multipart/encrypted` PGP/MIME
            or S/MIME `application/pkcs7-mime` enveloped data).
        detail (None | str | Unset): Human-readable reason, mainly for `missing_key` and `error`.
        key_id (None | str | Unset): Fingerprint or certificate serial of the key that decrypted it.
        protocol (None | SignatureProtocol | Unset):
    """

    status: EncryptionStatus
    detail: None | str | Unset = UNSET
    key_id: None | str | Unset = UNSET
    protocol: None | SignatureProtocol | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        status: str = self.status

        detail: None | str | Unset
        if isinstance(self.detail, Unset):
            detail = UNSET
        else:
            detail = self.detail

        key_id: None | str | Unset
        if isinstance(self.key_id, Unset):
            key_id = UNSET
        else:
            key_id = self.key_id

        protocol: None | str | Unset
        if isinstance(self.protocol, Unset):
            protocol = UNSET
        elif isinstance(self.protocol, str):
            protocol = self.protocol
        else:
            protocol = self.protocol

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "status": status,
            }
        )
        if detail is not UNSET:
            field_dict["detail"] = detail
        if key_id is not UNSET:
            field_dict["keyId"] = key_id
        if protocol is not UNSET:
            field_dict["protocol"] = protocol

        return field_dict

    @classmethod
    def from_dict(cls: type[T], src_dict: Mapping[str, Any]) -> T:
        d = dict(src_dict)
        status = check_encryption_status(d.pop("status"))

        def _parse_detail(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        detail = _parse_detail(d.pop("detail", UNSET))

        def _parse_key_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        key_id = _parse_key_id(d.pop("keyId", UNSET))

        def _parse_protocol(data: object) -> None | SignatureProtocol | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, str):
                    raise TypeError()
                protocol_type_1 = check_signature_protocol(data)

                return protocol_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(None | SignatureProtocol | Unset, data)

        protocol = _parse_protocol(d.pop("protocol", UNSET))

        message_encryption = cls(
            status=status,
            detail=detail,
            key_id=key_id,
            protocol=protocol,
        )

        message_encryption.additional_properties = d
        return message_encryption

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
