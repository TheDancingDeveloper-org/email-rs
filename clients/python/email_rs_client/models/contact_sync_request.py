from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field

from ..types import UNSET, Unset

T = TypeVar("T", bound="ContactSyncRequest")


@_attrs_define
class ContactSyncRequest:
    """`POST /accounts/{id}/contacts/sync` body. `carddavUrl`, when given, is
    stored as the account's CardDAV address-book URL (empty clears it).

        Attributes:
            carddav_url (None | str | Unset):
    """

    carddav_url: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        carddav_url: None | str | Unset
        if isinstance(self.carddav_url, Unset):
            carddav_url = UNSET
        else:
            carddav_url = self.carddav_url

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update({})
        if carddav_url is not UNSET:
            field_dict["carddavUrl"] = carddav_url

        return field_dict

    @classmethod
    def from_dict(cls: type[T], src_dict: Mapping[str, Any]) -> T:
        d = dict(src_dict)

        def _parse_carddav_url(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        carddav_url = _parse_carddav_url(d.pop("carddavUrl", UNSET))

        contact_sync_request = cls(
            carddav_url=carddav_url,
        )

        contact_sync_request.additional_properties = d
        return contact_sync_request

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
