//! The items of the app in the keychain of macOS.
//!
//! macOS lets an app read, change and delete the items that it has made, and asks the user about all others. Without a
//! certificate, every build of the app counts as another one. So the user has to allow each new build to read, and
//! nothing else here asks again.

use keyring::{Error, Result};
use security_framework::{
    base::Error as SystemError,
    item::{ItemClass, ItemSearchOptions, Reference, SearchResult},
    os::macos::keychain::{SecKeychain, SecPreferencesDomain},
};

use super::entry;

/// Stands in for an item while that is replaced.
fn copy_of(name: &str) -> String {
    format!("{name} copy")
}

pub(super) fn read(name: &str) -> Result<String> {
    match entry(name)?.get_password() {
        Err(Error::NoEntry) => entry(&copy_of(name))?.get_password(),
        read => read,
    }
}

pub(super) fn write(name: &str, text: &str) -> Result<()> {
    let item = entry(name)?;
    let changed = {
        let _quiet = SecKeychain::disable_user_interaction().map_err(failed)?;
        item.set_password(text)
    };
    if changed.is_ok() {
        return delete_item(&copy_of(name));
    }
    // Another build has made it, or the keychain is locked. Writing the copy unlocks it, so nothing is lost if the user
    // refuses that or the app ends before the new item is there.
    let copy = copy_of(name);
    delete_item(&copy)?;
    entry(&copy)?.set_password(text)?;
    delete_item(name)?;
    item.set_password(text)?;
    delete_item(&copy)
}

pub(super) fn delete(name: &str) -> Result<()> {
    // First the copy, which would come back without the item.
    delete_item(&copy_of(name))?;
    delete_item(name)
}

/// The way of `keyring` is newer, and only deletes what the user has allowed.
fn delete_item(name: &str) -> Result<()> {
    let keychain = SecKeychain::default_for_domain(SecPreferencesDomain::User).map_err(failed)?;
    let mut wanted = ItemSearchOptions::new();
    wanted.keychains(&[keychain]).class(ItemClass::generic_password()).service("ripgrip").account(name).load_refs(true);
    for found in wanted.search().unwrap_or_default() {
        if let SearchResult::Ref(Reference::KeychainItem(item)) = found {
            item.delete();
        }
    }
    Ok(())
}

fn failed(error: SystemError) -> Error {
    Error::PlatformFailure(Box::new(error))
}
