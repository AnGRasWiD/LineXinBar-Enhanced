//! The client's own collections: the groups somebody makes in Steam's library.
//!
//! They live in the client's cloud storage, under
//! `userdata/<id>/config/cloudstorage/`, as one JSON file per namespace —
//! `cloud-storage-namespace-1.json` is the collections. The file is a list of
//! `[key, entry]` pairs, and a collection is the entry whose key starts
//! `user-collections.`. Each entry's `value` is an *escaped* JSON document of
//! its own:
//!
//! ```text
//! ["user-collections.uc-0123456789ab",
//!  { "key": "user-collections.uc-0123456789ab",
//!    "timestamp": 1795281087,
//!    "value": "{\"id\":\"uc-0123456789ab\",\"name\":\"A Group\",\"added\":[440],\"removed\":[]}",
//!    "version": "1212" }]
//! ```
//!
//! Read for the shell's own grouping and written by it: a group made in this
//! shell is a group in Steam's library, which is what was asked for — *edycja
//! w LineXinBar, zapis do prawdziwych grup* — and it is the same file the
//! client itself reads, so the two agree by construction rather than by the
//! shell keeping a copy of something Valve already keeps.
//!
//! ## Writing is not casual
//!
//! The file belongs to Valve's client, and the client rewrites it as its
//! library changes. A write from here while it is *running* is therefore a
//! write that is lost at best and a library of half-exists groups at worst, so
//! the rule is the one the shell enforces before it calls any of the writers
//! here: the client is stopped first, and the file it is about to replace is
//! copied beside itself before it goes. Nothing in this module can ask whether
//! the client is running — see [`crate::client`] — so that half is the
//! caller's, and it is written up on each writer.
//!
//! The versions are the other half of it. Every entry carries a `version`, and
//! `cloud-storage-namespaces.json` beside the file carries the highest of them
//! for the namespace; the client's own last write left the two equal. A write
//! here takes the next number for its entry and moves the namespace's number
//! with it, which is what makes the change newer than what the cloud last saw
//! rather than a change the client may decide to overwrite.

use std::path::{Path, PathBuf};

/// What every collection's key starts with.
const PREFIX: &str = "user-collections.";

/// Which namespace holds the collections. Valve's own number for them, and the
/// same one on every machine this shell has met.
const NAMESPACE: u32 = 1;

/// One of the client's collections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    /// The id it is filed under, without the `user-collections.` prefix.
    pub id: String,
    pub name: String,
    /// The games in it, by app id, in the order the client wrote them.
    pub added: Vec<u32>,
    /// Games told to leave it out — a *dynamic* collection's exclusions, which
    /// is empty for a group somebody made by hand.
    pub removed: Vec<u32>,
    /// Whether this is one of the client's own filters rather than a group
    /// somebody made: `filterSpec` in the document, and the games come from
    /// the filter rather than from [`Collection::added`].
    pub dynamic: bool,
}

impl Collection {
    /// Whether this is a group somebody made, rather than one of the client's
    /// own filters — Installed, Favourites, Hidden.
    ///
    /// Only these are offered for editing: a filter has no list to change, and
    /// a shell that let somebody drag a game into "Installed" would be
    /// pretending it could install it.
    pub fn editable(&self) -> bool {
        !self.dynamic
    }
}

/// Why a write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// There is no collections file under that root: no client has ever run
    /// for this account on this machine.
    NoFile,
    /// The client has changes of its own waiting to be merged with the cloud —
    /// `cloud-storage-namespace-1.modified.json` is not empty. A write here
    /// would be racing them.
    ChangesWaiting,
    /// There is no collection with that id.
    NoSuchCollection,
    /// The collection is one of the client's own filters. See
    /// [`Collection::editable`].
    NotEditable,
    /// A name with nothing in it. The client draws such a group as a blank
    /// row, and a group nobody can name is a group nobody can find.
    Nameless,
    /// The disk would not take it.
    Io,
}

/// Every collection the account has, in the order the client wrote them.
///
/// The account's own file where the shell knows which account it is, and the
/// one written to most recently where it does not — the same rule
/// [`crate::library::shortcuts_in`] reads by, and for the same reason.
pub fn collections_in(root: &Path, steam_id: Option<u64>) -> Vec<Collection> {
    let Some(path) = storage_file(root, steam_id) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    collections_of(&text)
}

/// The collections out of one namespace file's text.
///
/// Separate from the reading above so that a file caught as the client is
/// writing it can be tried without a machine: a file that does not parse is no
/// collections, which is the same answer a machine with none gives.
pub fn collections_of(text: &str) -> Vec<Collection> {
    let Ok(entries) = serde_json::from_str::<Vec<(String, Entry)>>(text) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|(key, entry)| from_entry(key, entry))
        .collect()
}

/// Put a game into one of the groups somebody made.
///
/// **Only with the client stopped.** See the module note: it rewrites this
/// file as its own library changes, and a write it does not know about is a
/// write it will not keep. The caller is what knows — the shell asks
/// [`crate::client`] before it gets here — and what it does with the answer is
/// its own: this shell closes the client first, which is the one thing it can
/// do about it.
///
/// A game already in the group is not added twice, and one the group was told
/// to leave out is let back in: a press that did nothing visible because the
/// game was already there would read as a broken press, and one that stayed
/// out after being dragged in would read as a broken group.
pub fn add(root: &Path, steam_id: Option<u64>, id: &str, app_id: u32) -> Result<(), Refused> {
    edit(root, steam_id, id, |document| {
        document.added.retain(|had| had.0 != app_id);
        document.added.push(AppId(app_id));
        document.removed.retain(|had| had.0 != app_id);
    })
}

/// Take a game out of one of the groups somebody made.
///
/// A game that is not in it is left as it was, for the reason [`add`] says.
/// **Only with the client stopped.**
pub fn remove(root: &Path, steam_id: Option<u64>, id: &str, app_id: u32) -> Result<(), Refused> {
    edit(root, steam_id, id, |document| {
        document.added.retain(|had| had.0 != app_id);
    })
}

/// Make a new group, empty, and say what it was filed under.
///
/// The id is this shell's own — `uc-` and twelve hexadecimal digits, which is
/// the shape the client writes — because an id is only a key: nothing outside
/// the file knows it, and the client takes whatever it is given.
///
/// **Only with the client stopped.**
pub fn create(root: &Path, steam_id: Option<u64>, name: &str) -> Result<Collection, Refused> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Refused::Nameless);
    }
    let path = storage_file(root, steam_id).ok_or(Refused::NoFile)?;
    let mut file = File::read(&path)?;
    // Fresh each time rather than remembered, so that a group made after a
    // group was forgotten cannot land on the id that was forgotten.
    let id = file.fresh_id();
    let collection = Collection {
        id: id.clone(),
        name: name.to_string(),
        added: Vec::new(),
        removed: Vec::new(),
        dynamic: false,
    };
    file.put(&collection);
    file.write(&path)?;
    Ok(collection)
}

/// Rename one of the groups somebody made.
///
/// **Only with the client stopped.**
pub fn rename(root: &Path, steam_id: Option<u64>, id: &str, name: &str) -> Result<(), Refused> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Refused::Nameless);
    }
    edit(root, steam_id, id, |document| {
        document.name = name.to_string();
    })
}

/// Forget one of the groups somebody made.
///
/// The entry *stays* and is marked deleted, which is how the client itself
/// removes one: the cloud merges entries, and an entry that simply vanished
/// from this file is one the client would put back from the cloud.
///
/// **Only with the client stopped.**
pub fn forget(root: &Path, steam_id: Option<u64>, id: &str) -> Result<(), Refused> {
    let path = storage_file(root, steam_id).ok_or(Refused::NoFile)?;
    let mut file = File::read(&path)?;
    let key = format!("{PREFIX}{id}");
    if !file.entries.iter().any(|(had, _)| *had == key) {
        return Err(Refused::NoSuchCollection);
    }
    let version = file.next_version();
    if let Some((_, entry)) = file.entries.iter_mut().find(|(had, _)| *had == key) {
        entry.value = None;
        entry.is_deleted = true;
        entry.timestamp = now();
        entry.version = version;
    }
    file.write(&path)?;
    Ok(())
}

/// One change to a collection's document, and the writing of it.
fn edit(
    root: &Path,
    steam_id: Option<u64>,
    id: &str,
    change: impl FnOnce(&mut Document),
) -> Result<(), Refused> {
    let path = storage_file(root, steam_id).ok_or(Refused::NoFile)?;
    let mut file = File::read(&path)?;
    let version = file.next_version();
    let key = format!("{PREFIX}{id}");
    let Some((_, entry)) = file.entries.iter_mut().find(|(had, _)| *had == key) else {
        return Err(Refused::NoSuchCollection);
    };
    if entry.is_deleted {
        return Err(Refused::NoSuchCollection);
    }
    let mut document = entry
        .document()
        .ok_or(Refused::NoSuchCollection)?;
    if document.filter.is_some() {
        return Err(Refused::NotEditable);
    }
    let had = document.clone();
    change(&mut document);
    // A change that changes nothing is not written: the file belongs to the
    // client and its cloud, and a press on a game that is already in the group
    // has nothing to say to either of them.
    if document == had {
        return Ok(());
    }
    entry.set_document(&document);
    entry.timestamp = now();
    entry.version = version;
    file.write(&path)?;
    Ok(())
}

/// The `cloud-storage-namespace-1.json` to read: the account's own file where
/// the shell knows which account that is, and otherwise the one written to
/// most recently. See [`crate::library::shortcuts_in`], which reads its own
/// file the same way.
fn storage_file(root: &Path, steam_id: Option<u64>) -> Option<PathBuf> {
    let userdata = root.join("userdata");
    if let Some(id) = steam_id {
        let mine = userdata.join(id.to_string()).join("config").join("cloudstorage");
        let file = namespace_file(&mine);
        if file.is_file() {
            return Some(file);
        }
    }
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(&userdata).ok()?.flatten() {
        let file = namespace_file(&entry.path().join("config").join("cloudstorage"));
        let Ok(when) = file.metadata().and_then(|meta| meta.modified()) else {
            continue;
        };
        if newest.as_ref().is_none_or(|(had, _)| when > *had) {
            newest = Some((when, file));
        }
    }
    newest.map(|(_, file)| file)
}

fn namespace_file(directory: &Path) -> PathBuf {
    directory.join(format!("cloud-storage-namespace-{NAMESPACE}.json"))
}

/// Seconds since the epoch, which is what the entries count time in.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default()
}

/// One entry of a namespace file, as the client writes it.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
struct Entry {
    key: String,
    #[serde(default)]
    timestamp: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    is_deleted: bool,
    #[serde(default)]
    version: Version,
}

/// The entry's own version, which the client writes as a *string* — `"1185"`
/// — while this shell counts in numbers. Read either way, and written the way
/// the client writes it: the file belongs to the client and its cloud, and a
/// bare number where its own reader expects a string is a change it may well
/// drop.
///
/// Found on the real thing rather than reasoned about: every one of the 130
/// entries of an account's own file on 2026-12-12 carried `"version": "…"`,
/// and a reader that insisted on a number read *none* of them — the whole
/// list failed to parse, which came out as an account with no groups at all
/// and as a write refused for a file that was right there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Version(u64);

impl<'de> serde::Deserialize<'de> for Version {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let number = match &value {
            serde_json::Value::Number(number) => number.as_u64(),
            serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
            _ => None,
        };
        number.map(Version).ok_or_else(|| {
            serde::de::Error::custom("a version must be a number, or a number in a string")
        })
    }
}

impl serde::Serialize for Version {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.0.to_string())
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Entry {
    /// The collection's own document, out of the escaped JSON in `value`.
    fn document(&self) -> Option<Document> {
        serde_json::from_str(self.value.as_deref()?).ok()
    }

    /// Put a document back into `value`, escaped the way the client escapes
    /// it: a JSON string holding JSON.
    fn set_document(&mut self, document: &Document) {
        self.value = serde_json::to_string(document).ok();
    }
}

/// What a collection's own document holds.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
struct Document {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    added: Vec<AppId>,
    #[serde(default)]
    removed: Vec<AppId>,
    /// Present on the client's own filters, and the one thing that says a
    /// collection is not one to edit. Kept whole rather than read: what a
    /// filter *means* is the client's business, and a shell that parsed it
    /// would be the second thing in the session with an opinion about it.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "filterSpec")]
    filter: Option<serde_json::Value>,
}

/// One namespace file, read whole so that a change to one entry does not throw
/// away the others: showcases, what's-new markers and the rest of the client's
/// own keys live in the same file.
struct File {
    entries: Vec<(String, Entry)>,
}

impl File {
    fn read(path: &Path) -> Result<File, Refused> {
        // A file the client is in the middle of writing is refused rather than
        // half-read: every writer here is a change to something that is
        // already there, and a file that does not parse has nothing to change.
        let text = std::fs::read_to_string(path).map_err(|_| Refused::NoFile)?;
        let entries: Vec<(String, Entry)> =
            serde_json::from_str(&text).map_err(|_| Refused::NoFile)?;
        // The other half of "not while the client is running": changes of its
        // own waiting to be merged are changes a write here would race.
        let pending = path.with_file_name(format!(
            "cloud-storage-namespace-{NAMESPACE}.modified.json"
        ));
        if let Ok(text) = std::fs::read_to_string(&pending) {
            if serde_json::from_str::<Vec<serde_json::Value>>(&text).is_ok_and(|list| !list.is_empty())
            {
                return Err(Refused::ChangesWaiting);
            }
        }
        Ok(File { entries })
    }

    /// The next version any entry may take: one past the highest the file has,
    /// which is also the number the namespace's own mapping carries.
    fn next_version(&self) -> Version {
        Version(
            self.entries
                .iter()
                .map(|(_, entry)| entry.version.0)
                .max()
                .unwrap_or(0)
                + 1,
        )
    }

    /// An id no collection in this file uses.
    fn fresh_id(&self) -> String {
        let mut seed = now() ^ (std::process::id() as u64) << 32;
        loop {
            // A small xorshift rather than a dependency: what this needs to be
            // is unique among the groups of one account, not unguessable.
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let id = format!("uc-{:012x}", seed & 0xffff_ffff_ffff);
            if !self
                .entries
                .iter()
                .any(|(key, _)| key == &format!("{PREFIX}{id}"))
            {
                return id;
            }
        }
    }

    /// Put a collection into the file, as a new entry.
    fn put(&mut self, collection: &Collection) {
        let version = self.next_version();
        let document = Document {
            id: collection.id.clone(),
            name: collection.name.clone(),
            added: collection.added.iter().copied().map(AppId).collect(),
            removed: collection.removed.iter().copied().map(AppId).collect(),
            filter: None,
        };
        let mut entry = Entry {
            key: format!("{PREFIX}{}", collection.id),
            timestamp: now(),
            value: None,
            is_deleted: false,
            version,
        };
        entry.set_document(&document);
        self.entries.push((entry.key.clone(), entry));
    }

    /// Write the file back, with a copy of what it replaced beside it.
    fn write(&self, path: &Path) -> Result<(), Refused> {
        // Beside the file and not over it: the client never looks at this
        // name, and the user asked for a backup — *bezpośrednio w plikach
        // launcherów, z backupem*.
        let backup = path.with_extension("json.lxb-backup");
        std::fs::copy(path, &backup).map_err(|_| Refused::Io)?;
        let text = serde_json::to_string(&self.entries).map_err(|_| Refused::Io)?;
        // Written whole and then moved into place, so that a write that fails
        // halfway leaves the file it was changing rather than half of one.
        let temporary = path.with_extension("json.lxb-writing");
        std::fs::write(&temporary, text).map_err(|_| Refused::Io)?;
        std::fs::rename(&temporary, path).map_err(|_| Refused::Io)?;
        // And the namespace's own number moved with the entries', which is
        // what the client left the two of them as. See the module note.
        let _ = raise_namespace(path, self.next_version().0.saturating_sub(1));
        tracing::info!(
            path = %path.display(),
            backup = %backup.display(),
            "wrote the client's collections, with a copy of what was there"
        );
        Ok(())
    }
}

/// Move the namespace's number in `cloud-storage-namespaces.json` up to
/// `version`, if it is not already there.
///
/// Best effort: a mapping that cannot be written leaves the entries' own
/// versions, which are what the merge is actually decided by, and the shell
/// has already said in the journal what it wrote.
fn raise_namespace(path: &Path, version: u64) -> std::io::Result<()> {
    let mapping = path.with_file_name("cloud-storage-namespaces.json");
    let text = std::fs::read_to_string(&mapping)?;
    let mut list: Vec<(u32, String)> = serde_json::from_str(&text)?;
    let mut changed = false;
    for (number, name) in &mut list {
        if *number == NAMESPACE {
            let had = name.trim().parse::<u64>().unwrap_or(0);
            if had < version {
                *name = version.to_string();
                changed = true;
            }
        }
    }
    if !changed {
        return Ok(());
    }
    std::fs::copy(&mapping, mapping.with_extension("json.lxb-backup"))?;
    std::fs::write(&mapping, serde_json::to_string(&list)?)?;
    Ok(())
}

/// A collection out of one entry, or `None` for anything that is not one.
fn from_entry(key: &str, entry: &Entry) -> Option<Collection> {
    let id = key.strip_prefix(PREFIX)?;
    if entry.is_deleted {
        return None;
    }
    let document = entry.document()?;
    Some(Collection {
        id: id.to_string(),
        name: document.name,
        added: document.added.into_iter().map(|id| id.0).collect(),
        removed: document.removed.into_iter().map(|id| id.0).collect(),
        dynamic: document.filter.is_some(),
    })
}

/// An app id as the client writes it: a number in this file, and the same
/// number as a string in some of the client's others. Read either way, and
/// written as the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppId(u32);

impl<'de> serde::Deserialize<'de> for AppId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        let id = match &value {
            serde_json::Value::Number(number) => number.as_u64(),
            serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
            _ => None,
        };
        id.and_then(|id| u32::try_from(id).ok())
            .map(AppId)
            .ok_or_else(|| serde::de::Error::custom(format!("an app id as {value}")))
    }
}

impl serde::Serialize for AppId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_u32(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "lxb-steam-collections-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ))
    }

    /// A namespace file of the shape the client writes: two groups somebody
    /// made — one of them a *filter* — a group that was deleted, and one of
    /// the client's own keys, which a write here must not touch.
    fn namespace_file() -> String {
        let document = |id: &str, name: &str, added: &[u32], filter: bool| {
            let mut document = serde_json::json!({
                "id": id,
                "name": name,
                "added": added,
                "removed": [],
            });
            if filter {
                document["filterSpec"] = serde_json::json!({
                    "nFormatVersion": 2,
                    "strSearchText": "",
                    "filterGroups": [{ "rgOptions": [1], "bAcceptUnion": false }],
                });
            }
            serde_json::to_string(&document).unwrap()
        };
        serde_json::json!([
            ["user-collections.uc-aaaa", {
                "key": "user-collections.uc-aaaa",
                "timestamp": 1_700_000_000u64,
                "value": document("uc-aaaa", "Group A", &[440, 620], false),
                "version": "12",
            }],
            ["user-collections.uc-bbbb", {
                "key": "user-collections.uc-bbbb",
                "timestamp": 1_700_000_000u64,
                "value": document("uc-bbbb", "Installed", &[], true),
                "version": "13",
            }],
            ["user-collections.uc-cccc", {
                "key": "user-collections.uc-cccc",
                "timestamp": 1_700_000_000u64,
                "is_deleted": true,
                "version": "14",
            }],
            ["showcases.0", {
                "key": "showcases.0",
                "timestamp": 1_700_000_000u64,
                "value": "{\"name\":\"Showcase\"}",
                "version": "11",
            }],
        ])
        .to_string()
    }

    /// The reading, and what it does with the client's own kinds of entry.
    #[test]
    fn a_namespace_file_reads_as_the_groups_in_it() {
        let collections = collections_of(&namespace_file());
        assert_eq!(
            collections.len(),
            2,
            "a deleted group and a showcase are not groups: {collections:?}"
        );
        assert_eq!(collections[0].id, "uc-aaaa");
        assert_eq!(collections[0].name, "Group A");
        assert_eq!(collections[0].added, vec![440, 620]);
        assert!(collections[0].editable());
        assert!(collections[1].dynamic, "the client's own Installed filter");
        assert!(!collections[1].editable(), "a filter has no list to change");

        // A file caught mid-write, or one that is not this file at all, is no
        // groups rather than a panic — the same answer a machine with none
        // gives.
        assert!(collections_of("not json").is_empty());
        assert!(collections_of("[]").is_empty());
    }

    /// The writers, against a file on a scratch disk: the change lands, the
    /// client's other keys survive, the versions move, and what was there is
    /// kept beside it.
    #[test]
    fn a_write_changes_one_group_and_keeps_everything_else() {
        let root = scratch("write");
        let directory = root.join("userdata").join("12345").join("config").join("cloudstorage");
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        std::fs::write(directory.join("cloud-storage-namespace-1.json"), namespace_file())
            .expect("a namespace file");
        std::fs::write(
            directory.join("cloud-storage-namespaces.json"),
            r#"[[3,"0"],[1,"14"],[4,"0"]]"#,
        )
        .expect("a mapping");

        add(&root, Some(12345), "uc-aaaa", 730).expect("a game into a group");
        // Twice is once: a press that did nothing visible because the game was
        // already there would read as a broken press.
        add(&root, Some(12345), "uc-aaaa", 730).expect("the same game again");
        remove(&root, Some(12345), "uc-aaaa", 440).expect("a game out of a group");

        let collections = collections_in(&root, Some(12345));
        let group = collections.iter().find(|one| one.id == "uc-aaaa").unwrap();
        assert_eq!(group.added, vec![620, 730], "in it once, and the other out");

        let text =
            std::fs::read_to_string(directory.join("cloud-storage-namespace-1.json")).unwrap();
        assert!(text.contains("showcases.0"), "the client's own key survives");
        // Two changes were written and one was nothing: the second `add` of
        // the same game left the file alone, so the version moved twice.
        // As a string, the way the client writes it — see [`Version`].
        assert!(text.contains("\"version\":\"16\""), "the next version: {text}");
        assert!(
            directory.join("cloud-storage-namespace-1.json.lxb-backup").is_file(),
            "what was there is kept beside it"
        );
        let mapping =
            std::fs::read_to_string(directory.join("cloud-storage-namespaces.json")).unwrap();
        assert!(mapping.contains("\"16\""), "and the namespace moved with it: {mapping}");

        // Making, renaming and forgetting one.
        let made = create(&root, Some(12345), "Group B").expect("a new group");
        assert!(made.id.starts_with("uc-"), "an id of the client's own shape");
        assert!(made.added.is_empty());
        rename(&root, Some(12345), &made.id, "Group C").expect("a rename");
        let named = collections_in(&root, Some(12345));
        assert_eq!(
            named.iter().find(|one| one.id == made.id).unwrap().name,
            "Group C"
        );
        forget(&root, Some(12345), &made.id).expect("a group forgotten");
        assert!(
            collections_in(&root, Some(12345))
                .iter()
                .all(|one| one.id != made.id),
            "and gone from the reading"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    /// And what is refused, each for its own reason.
    #[test]
    fn a_write_that_should_not_happen_does_not() {
        let root = scratch("refused");
        let directory = root.join("userdata").join("12345").join("config").join("cloudstorage");
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        std::fs::write(directory.join("cloud-storage-namespace-1.json"), namespace_file())
            .expect("a namespace file");

        assert_eq!(
            add(&root, Some(12345), "uc-bbbb", 1),
            Err(Refused::NotEditable),
            "a game cannot be dragged into the client's own Installed filter"
        );
        assert_eq!(create(&root, Some(12345), "   "), Err(Refused::Nameless));
        assert_eq!(
            forget(&root, Some(12345), "uc-nope"),
            Err(Refused::NoSuchCollection)
        );

        // Changes of the client's own waiting to be merged: a write here would
        // be racing them. See [`Refused::ChangesWaiting`].
        std::fs::write(
            directory.join("cloud-storage-namespace-1.modified.json"),
            "[1]",
        )
        .expect("a pending change");
        assert_eq!(
            add(&root, Some(12345), "uc-aaaa", 1),
            Err(Refused::ChangesWaiting)
        );

        // And a machine with no client at all has no file to write to.
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(
            add(&root, Some(12345), "uc-aaaa", 1),
            Err(Refused::NoFile)
        );
    }

    /// An entry's version reads as a number or as a number in a string.
    ///
    /// Both shapes exist in the wild — the client writes strings, and this
    /// shell's first reader wrote numbers — and the reader that took one and
    /// not the other read *no* entry of a real file, which came out as an
    /// account with no groups at all. See [`Version`].
    #[test]
    fn a_version_reads_either_way_round() {
        let entry = |id: &str, name: &str, version: serde_json::Value| {
            serde_json::json!([format!("user-collections.{id}"), {
                "key": format!("user-collections.{id}"),
                "timestamp": 1_700_000_000u64,
                "value": serde_json::to_string(&serde_json::json!({
                    "id": id,
                    "name": name,
                    "added": [],
                    "removed": [],
                }))
                .unwrap(),
                "version": version,
            }])
        };
        let text = serde_json::to_string(&serde_json::json!([
            entry("uc-number", "As a number", serde_json::json!(12)),
            entry("uc-string", "As a string", serde_json::json!("13")),
        ]))
        .unwrap();
        let names: Vec<String> = collections_of(&text)
            .into_iter()
            .map(|group| group.name)
            .collect();
        assert_eq!(names, vec!["As a number", "As a string"]);
    }
}
