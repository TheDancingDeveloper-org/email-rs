from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field

from ..models.signature_protocol import SignatureProtocol, check_signature_protocol
from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.outgoing_attachment import OutgoingAttachment


T = TypeVar("T", bound="SendRequest")


@_attrs_define
class SendRequest:
    """
    Attributes:
        account_id (str):
        bcc (list[str]):
        cc (list[str]):
        subject (str):
        to (list[str]):
        attachments (list[OutgoingAttachment] | Unset):
        crypto_protocol (None | SignatureProtocol | Unset):
        encrypt (bool | Unset): Encrypt the message to every recipient's stored public key or
            certificate (and to the sender's own, when one is stored).
        html_body (None | str | Unset):
        identity_id (None | str | Unset): Send From this identity (`GET /accounts/{id}/identities`). Omitted or
            `"default"` sends From the account's own address.
        in_reply_to (None | str | Unset):
        send_at (None | str | Unset):
        send_delay_seconds (int | None | Unset):
        sign (bool | Unset): Sign the message with the sender's stored key (`/crypto/keys`).
        text_body (None | str | Unset):
    """

    account_id: str
    bcc: list[str]
    cc: list[str]
    subject: str
    to: list[str]
    attachments: list[OutgoingAttachment] | Unset = UNSET
    crypto_protocol: None | SignatureProtocol | Unset = UNSET
    encrypt: bool | Unset = UNSET
    html_body: None | str | Unset = UNSET
    identity_id: None | str | Unset = UNSET
    in_reply_to: None | str | Unset = UNSET
    send_at: None | str | Unset = UNSET
    send_delay_seconds: int | None | Unset = UNSET
    sign: bool | Unset = UNSET
    text_body: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        account_id = self.account_id

        bcc = self.bcc

        cc = self.cc

        subject = self.subject

        to = self.to

        attachments: list[dict[str, Any]] | Unset = UNSET
        if not isinstance(self.attachments, Unset):
            attachments = []
            for attachments_item_data in self.attachments:
                attachments_item = attachments_item_data.to_dict()
                attachments.append(attachments_item)

        crypto_protocol: None | str | Unset
        if isinstance(self.crypto_protocol, Unset):
            crypto_protocol = UNSET
        elif isinstance(self.crypto_protocol, str):
            crypto_protocol = self.crypto_protocol
        else:
            crypto_protocol = self.crypto_protocol

        encrypt = self.encrypt

        html_body: None | str | Unset
        if isinstance(self.html_body, Unset):
            html_body = UNSET
        else:
            html_body = self.html_body

        identity_id: None | str | Unset
        if isinstance(self.identity_id, Unset):
            identity_id = UNSET
        else:
            identity_id = self.identity_id

        in_reply_to: None | str | Unset
        if isinstance(self.in_reply_to, Unset):
            in_reply_to = UNSET
        else:
            in_reply_to = self.in_reply_to

        send_at: None | str | Unset
        if isinstance(self.send_at, Unset):
            send_at = UNSET
        else:
            send_at = self.send_at

        send_delay_seconds: int | None | Unset
        if isinstance(self.send_delay_seconds, Unset):
            send_delay_seconds = UNSET
        else:
            send_delay_seconds = self.send_delay_seconds

        sign = self.sign

        text_body: None | str | Unset
        if isinstance(self.text_body, Unset):
            text_body = UNSET
        else:
            text_body = self.text_body

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "accountId": account_id,
                "bcc": bcc,
                "cc": cc,
                "subject": subject,
                "to": to,
            }
        )
        if attachments is not UNSET:
            field_dict["attachments"] = attachments
        if crypto_protocol is not UNSET:
            field_dict["cryptoProtocol"] = crypto_protocol
        if encrypt is not UNSET:
            field_dict["encrypt"] = encrypt
        if html_body is not UNSET:
            field_dict["htmlBody"] = html_body
        if identity_id is not UNSET:
            field_dict["identityId"] = identity_id
        if in_reply_to is not UNSET:
            field_dict["inReplyTo"] = in_reply_to
        if send_at is not UNSET:
            field_dict["sendAt"] = send_at
        if send_delay_seconds is not UNSET:
            field_dict["sendDelaySeconds"] = send_delay_seconds
        if sign is not UNSET:
            field_dict["sign"] = sign
        if text_body is not UNSET:
            field_dict["textBody"] = text_body

        return field_dict

    @classmethod
    def from_dict(cls: type[T], src_dict: Mapping[str, Any]) -> T:
        from ..models.outgoing_attachment import OutgoingAttachment  # noqa: PLC0415

        d = dict(src_dict)
        account_id = d.pop("accountId")

        bcc = cast(list[str], d.pop("bcc"))

        cc = cast(list[str], d.pop("cc"))

        subject = d.pop("subject")

        to = cast(list[str], d.pop("to"))

        _attachments = d.pop("attachments", UNSET)
        attachments: list[OutgoingAttachment] | Unset = UNSET
        if _attachments is not UNSET:
            attachments = []
            for attachments_item_data in _attachments:
                attachments_item = OutgoingAttachment.from_dict(attachments_item_data)

                attachments.append(attachments_item)

        def _parse_crypto_protocol(data: object) -> None | SignatureProtocol | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, str):
                    raise TypeError()
                crypto_protocol_type_1 = check_signature_protocol(data)

                return crypto_protocol_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(None | SignatureProtocol | Unset, data)

        crypto_protocol = _parse_crypto_protocol(d.pop("cryptoProtocol", UNSET))

        encrypt = d.pop("encrypt", UNSET)

        def _parse_html_body(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        html_body = _parse_html_body(d.pop("htmlBody", UNSET))

        def _parse_identity_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        identity_id = _parse_identity_id(d.pop("identityId", UNSET))

        def _parse_in_reply_to(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        in_reply_to = _parse_in_reply_to(d.pop("inReplyTo", UNSET))

        def _parse_send_at(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        send_at = _parse_send_at(d.pop("sendAt", UNSET))

        def _parse_send_delay_seconds(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        send_delay_seconds = _parse_send_delay_seconds(d.pop("sendDelaySeconds", UNSET))

        sign = d.pop("sign", UNSET)

        def _parse_text_body(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        text_body = _parse_text_body(d.pop("textBody", UNSET))

        send_request = cls(
            account_id=account_id,
            bcc=bcc,
            cc=cc,
            subject=subject,
            to=to,
            attachments=attachments,
            crypto_protocol=crypto_protocol,
            encrypt=encrypt,
            html_body=html_body,
            identity_id=identity_id,
            in_reply_to=in_reply_to,
            send_at=send_at,
            send_delay_seconds=send_delay_seconds,
            sign=sign,
            text_body=text_body,
        )

        send_request.additional_properties = d
        return send_request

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
