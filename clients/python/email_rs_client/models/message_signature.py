from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field

from ..models.signature_protocol import SignatureProtocol, check_signature_protocol
from ..models.signature_verification_status import SignatureVerificationStatus, check_signature_verification_status
from ..types import UNSET, Unset

T = TypeVar("T", bound="MessageSignature")


@_attrs_define
class MessageSignature:
    """Signature verification result and signer details for a message.

    Attributes:
        status (SignatureVerificationStatus): Outcome of verifying a message's cryptographic signature.
        detail (None | str | Unset): Human-readable reason, mainly for `invalid`, `unknown_key` and `error`.
        key_id (None | str | Unset): OpenPGP fingerprint, or the S/MIME certificate serial number.
        protocol (None | SignatureProtocol | Unset):
        signer_email (None | str | Unset):
        signer_name (None | str | Unset):
    """

    status: SignatureVerificationStatus
    detail: None | str | Unset = UNSET
    key_id: None | str | Unset = UNSET
    protocol: None | SignatureProtocol | Unset = UNSET
    signer_email: None | str | Unset = UNSET
    signer_name: None | str | Unset = UNSET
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

        signer_email: None | str | Unset
        if isinstance(self.signer_email, Unset):
            signer_email = UNSET
        else:
            signer_email = self.signer_email

        signer_name: None | str | Unset
        if isinstance(self.signer_name, Unset):
            signer_name = UNSET
        else:
            signer_name = self.signer_name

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
        if signer_email is not UNSET:
            field_dict["signerEmail"] = signer_email
        if signer_name is not UNSET:
            field_dict["signerName"] = signer_name

        return field_dict

    @classmethod
    def from_dict(cls: type[T], src_dict: Mapping[str, Any]) -> T:
        d = dict(src_dict)
        status = check_signature_verification_status(d.pop("status"))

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

        def _parse_signer_email(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        signer_email = _parse_signer_email(d.pop("signerEmail", UNSET))

        def _parse_signer_name(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        signer_name = _parse_signer_name(d.pop("signerName", UNSET))

        message_signature = cls(
            status=status,
            detail=detail,
            key_id=key_id,
            protocol=protocol,
            signer_email=signer_email,
            signer_name=signer_name,
        )

        message_signature.additional_properties = d
        return message_signature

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
