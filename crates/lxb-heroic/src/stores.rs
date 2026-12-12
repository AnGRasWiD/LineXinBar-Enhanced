//! The other stores Heroic holds: GOG through gogdl, and Amazon through nile.
//!
//! Heroic normalizes every store's library into one shape of its own — the
//! `GameInfo` its window draws its rows from — and caches each store's under
//! `store_cache/`: `gog_library.json` under the key `games`, and
//! `nile_library.json` under the key `library`. Two files, one shape, so one
//! reader serves both.
//!
//! **Read, never asked for.** There is no `gogdl list` here and no `nile`
//! verb: both are Heroic's own tools over accounts this shell never touches,
//! and a store nobody has logged into has no file to read at all. What
//! refreshes them is Heroic — the shell's own way to refresh one of these is
//! to open Heroic, whose store page is what fetches the list.
//!
//! ## What counts as a game
//!
//! The same rule the Epic side reads, in the shape these files state it: a
//! DLC is not a game. Heroic's GOG library carries every add-on somebody owns
//! beside the titles, and one of them on the bar would be a row that installs
//! nothing playable.

use serde::Deserialize;
use serde_json::Value;

use crate::heroic::Paths;
use crate::report::{Game, Installed, Runner};

/// Every game one store holds, alphabetical by title.
pub fn read(paths: &Paths, runner: Runner) -> Vec<Game> {
    let Some(file) = cache_file(runner) else {
        return Vec::new();
    };
    let at = paths.store_cache().join(file);
    let Ok(text) = std::fs::read_to_string(&at) else {
        return Vec::new();
    };
    let Ok(cached) = serde_json::from_str::<Cached>(&text) else {
        eprintln!("stores: {} is not one I can read", at.display());
        return Vec::new();
    };
    // Which key the list is under is the only difference between the two
    // files, and each store writes its own: GOG under `games`, Amazon under
    // `library`. A file that has neither is a store that has not been
    // fetched yet.
    let entries = match runner {
        Runner::Gog => cached.games,
        Runner::Nile => cached.library,
        Runner::Legendary => Vec::new(),
    };
    let played = crate::library::playtimes(paths);
    let mut games: Vec<Game> = entries
        .into_iter()
        .filter_map(|info| game(info, runner, &played))
        .collect();
    games.sort_by_key(|game| game.title.to_lowercase());
    games
}

/// Whether this store has a library cached at all — which, for a store that
/// keeps nothing on the disk until somebody logs in, is the same answer as
/// whether anybody has.
pub fn has_a_library(paths: &Paths, runner: Runner) -> bool {
    cache_file(runner)
        .map(|file| paths.store_cache().join(file).is_file())
        .unwrap_or(false)
}

fn cache_file(runner: Runner) -> Option<&'static str> {
    match runner {
        Runner::Gog => Some("gog_library.json"),
        Runner::Nile => Some("nile_library.json"),
        Runner::Legendary => None,
    }
}

/// One store's cache file: both keys, because the file does not say which
/// store it is and the caller does.
#[derive(Debug, Default, Deserialize)]
struct Cached {
    #[serde(default)]
    games: Vec<GameInfo>,
    #[serde(default)]
    library: Vec<GameInfo>,
}

/// One game, as Heroic's window keeps it.
///
/// The field names are Heroic's own and they are not consistent — `app_name`
/// and `is_installed` are snake case, `canRunOffline` is not — so each one is
/// named here rather than renamed wholesale.
#[derive(Debug, Deserialize)]
struct GameInfo {
    app_name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    developer: Option<String>,
    /// The tall box, which is the cover on the card.
    #[serde(default)]
    art_cover: Option<String>,
    /// Heroic's older name for the same picture, and the one a library
    /// fetched by an older Heroic carries.
    #[serde(default)]
    art_square: Option<String>,
    /// The wide box, which stands behind the display.
    #[serde(default)]
    art_background: Option<String>,
    #[serde(default)]
    art_logo: Option<String>,
    #[serde(default)]
    is_installed: bool,
    #[serde(default)]
    install: Install,
    #[serde(default, rename = "canRunOffline")]
    can_run_offline: bool,
}

#[derive(Debug, Default, Deserialize)]
struct Install {
    #[serde(default)]
    install_path: String,
    #[serde(default)]
    install_size_bytes: Option<u64>,
    #[serde(default)]
    is_dlc: bool,
    #[serde(default)]
    version: Option<String>,
}

fn game(info: GameInfo, runner: Runner, played: &Value) -> Option<Game> {
    if info.install.is_dlc {
        return None;
    }
    let installed = info.is_installed.then(|| Installed {
        path: Some(info.install.install_path.clone()).filter(|path| !path.is_empty()),
        size: info.install.install_size_bytes.unwrap_or(0),
        version: info.install.version.clone(),
        // Update checking is Heroic's own business on these stores: what it
        // knows is a version it fetched, and comparing it against a remote one
        // is a network round trip this reader never makes.
        update: false,
    });
    let times = &played[&info.app_name];
    let fetched = |kind| {
        let root = crate::art::cache()?;
        crate::art::cached(&root, &info.app_name, kind).map(|at| at.to_string_lossy().into_owned())
    };
    let cover = info
        .art_cover
        .clone()
        .or_else(|| info.art_square.clone())
        .filter(|url| !url.trim().is_empty());
    Some(Game {
        runner,
        title: if info.title.trim().is_empty() {
            info.app_name.clone()
        } else {
            info.title.trim().to_string()
        },
        developer: info
            .developer
            .filter(|name| !name.trim().is_empty()),
        cover,
        hero: info
            .art_background
            .filter(|url| !url.trim().is_empty()),
        logo: info.art_logo.filter(|url| !url.trim().is_empty()),
        cover_file: fetched(crate::art::Kind::Cover),
        hero_file: fetched(crate::art::Kind::Hero),
        logo_file: fetched(crate::art::Kind::Logo),
        installed,
        // Another store's game is not one of the two stores that run through
        // Epic, which is what this field is about.
        store: None,
        offline: info.can_run_offline,
        // Heroic syncs GOG's and Amazon's cloud saves itself, on its own
        // terms; nothing here claims otherwise.
        cloud_saves: false,
        played_minutes: times["totalPlayed"].as_u64().unwrap_or(0),
        last_played: times["lastPlayed"].as_str().map(str::to_string),
        achievements: None,
        app_name: info.app_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A scratch Heroic configuration with the two cache files in it.
    fn heroic(config: &serde_json::Value, nile: &serde_json::Value) -> Paths {
        let root = std::env::temp_dir().join(format!(
            "lxb-heroic-stores-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("store_cache")).expect("a cache directory");
        std::fs::create_dir_all(root.join("store")).expect("Heroic's own store directory");
        std::fs::write(
            root.join("store_cache/gog_library.json"),
            serde_json::to_string(config).unwrap(),
        )
        .expect("a GOG library");
        std::fs::write(
            root.join("store_cache/nile_library.json"),
            serde_json::to_string(nile).unwrap(),
        )
        .expect("an Amazon library");
        std::fs::write(
            root.join("store/timestamp.json"),
            json!({
                "gog-one": {"totalPlayed": 90, "lastPlayed": "2026-12-01T10:00:00.000Z"},
            })
            .to_string(),
        )
        .ok();
        Paths::at(root)
    }

    fn gog_game(app: &str, title: &str, installed: bool) -> Value {
        json!({
            "app_name": app,
            "title": title,
            "developer": "Somebody",
            "art_cover": format!("https://images.gog.com/{app}.jpg"),
            "art_background": format!("https://images.gog.com/{app}-bg.jpg"),
            "art_logo": format!("https://images.gog.com/{app}-logo.png"),
            "is_installed": installed,
            "install": {
                "install_path": format!("/games/{title}"),
                "install_size_bytes": 1_500_000_000u64,
                "is_dlc": false,
                "version": "1.0",
            },
            "canRunOffline": true,
        })
    }

    /// Both files read, with the key each store writes, and everything a row
    /// needs is on the game: the store it belongs to, its pictures, and
    /// whether it is on the disk.
    #[test]
    fn the_other_stores_read_out_of_heroics_own_caches() {
        let paths = heroic(
            &json!({
                "games": [
                    gog_game("gog-one", "A GOG Game", true),
                    json!({
                        "app_name": "gog-dlc",
                        "title": "A GOG Game — Extra",
                        "is_installed": false,
                        "install": {"is_dlc": true},
                    }),
                ],
            }),
            &json!({
                "library": [
                    json!({
                        "app_name": "nile-one",
                        "title": "An Amazon Game",
                        "art_square": "https://m.media-amazon.com/nile-one.jpg",
                        "is_installed": false,
                        "install": {"is_dlc": false},
                        "canRunOffline": false,
                    }),
                ],
            }),
        );

        let gog = read(&paths, Runner::Gog);
        assert_eq!(gog.len(), 1, "the add-on is not a game");
        let game = &gog[0];
        assert_eq!(game.runner, Runner::Gog);
        assert_eq!(game.title, "A GOG Game");
        assert_eq!(
            game.cover.as_deref(),
            Some("https://images.gog.com/gog-one.jpg")
        );
        assert_eq!(
            game.installed.as_ref().and_then(|it| it.path.as_deref()),
            Some("/games/A GOG Game")
        );
        assert_eq!(
            game.installed.as_ref().map(|it| it.size),
            Some(1_500_000_000)
        );
        assert_eq!(game.played_minutes, 90, "Heroic's own playtime, by app");
        assert_eq!(
            game.last_played.as_deref(),
            Some("2026-12-01T10:00:00.000Z")
        );

        let nile = read(&paths, Runner::Nile);
        assert_eq!(nile.len(), 1);
        assert_eq!(nile[0].runner, Runner::Nile);
        assert_eq!(nile[0].title, "An Amazon Game");
        assert_eq!(
            nile[0].cover.as_deref(),
            Some("https://m.media-amazon.com/nile-one.jpg"),
            "the older name for the same picture is read too"
        );
        assert!(nile[0].installed.is_none());
        assert!(!nile[0].offline);

        assert!(has_a_library(&paths, Runner::Gog));
        assert!(has_a_library(&paths, Runner::Nile));
        assert!(!has_a_library(&paths, Runner::Legendary));
    }

    /// A store nobody has logged into has no file, and a file that is not one
    /// this reader understands is not a crash: both are an empty library.
    #[test]
    fn a_store_with_no_library_reads_as_no_games() {
        let root = std::env::temp_dir().join(format!(
            "lxb-heroic-stores-empty-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&root).ok();
        let paths = Paths::at(root.clone());
        assert!(read(&paths, Runner::Gog).is_empty());
        assert!(!has_a_library(&paths, Runner::Gog));

        std::fs::create_dir_all(root.join("store_cache")).ok();
        std::fs::write(root.join("store_cache/gog_library.json"), "not json at all").ok();
        assert!(read(&paths, Runner::Gog).is_empty());
    }
}
