use security_framework::item::{ItemClass, ItemSearchOptions, Limit};

pub(crate) use security_framework::base::Error;
pub(crate) use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

/// Reads only the item's attributes, so it never asks to unlock it.
pub(crate) fn has_generic_password(service: &str, account: &str) -> bool {
    ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(service)
        .account(account)
        .load_attributes(true)
        .limit(Limit::Max(1))
        .search()
        .is_ok_and(|found| !found.is_empty())
}
