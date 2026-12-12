//! The groups a library's games are listed in.
//!
//! A group is one of Valve's client's own collections — see
//! [`lxb_steam::collections`], which reads and writes them — so what this
//! module decides is only how they are *arranged* on the bar. The arrangement
//! the user asked for, in their own words:
//!
//! * the games in no group at all come first, standing on their own;
//! * then a section for each group that has something installed in it;
//! * then the automatic group of installed games in no group — the same games
//!   as the top of the column, said again under a heading, because a user
//!   walking down the list of groups should not have to remember which games
//!   were missing from it;
//! * and last, everything not on the disk, under one heading, with the groups
//!   those games belong to as its subgroups.
//!
//! A game that is in a group is listed *twice*: once under the group and once
//! in the bare stretch at the top. That is deliberate — *gra pokazuje się i w
//! grupie, i bez grupy* — and it is what makes the top of the column the whole
//! library whatever the groups do.
//!
//! The four modes are the four answers to "how much of that do you want":
//! [`Mode::Classic`] is the flat column there has always been, and the other
//! three are the pieces of the arrangement above. Nothing here draws anything;
//! the sections come back in the order they are to be drawn in, and
//! [`crate::steam`] turns them into rows.

use lxb_steam::collections::Collection;
use lxb_steam::library::Game;

/// How a library is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The flat column there has always been: every game in the library's own
    /// order, and no groups at all.
    Classic,
    /// The games in no group, and then everything else under one heading.
    Simple,
    /// Only the groups: the sections for the groups that have something
    /// installed, and then everything else under one heading.
    Compact,
    /// All of it. The default, and the one the user asked for.
    #[default]
    Mixed,
}

impl Mode {
    /// The name the settings file holds it under, which is also what the rows
    /// of the Grouping list are keyed on.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Classic => "classic",
            Mode::Simple => "simple",
            Mode::Compact => "compact",
            Mode::Mixed => "mixed",
        }
    }

    /// And the mode that name means, `None` for a name this shell does not
    /// have — a file from a later version keeps its word, and the default is
    /// what the session comes up in.
    pub fn from_key(key: &str) -> Option<Mode> {
        match key {
            "classic" => Some(Mode::Classic),
            "simple" => Some(Mode::Simple),
            "compact" => Some(Mode::Compact),
            "mixed" => Some(Mode::Mixed),
            _ => None,
        }
    }

    /// What each one is called on the Grouping list, in the user's words.
    pub fn said(self) -> &'static str {
        match self {
            Mode::Classic => "settings-grouping-classic",
            Mode::Simple => "settings-grouping-simple",
            Mode::Compact => "settings-grouping-compact",
            Mode::Mixed => "settings-grouping-mixed",
        }
    }
}

/// What the column shows, of what the library holds.
///
/// The switches the user asked for, and they are all on by default: a session
/// that has never opened the settings page gets the arrangement as it was
/// described to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Showing {
    /// Which arrangement.
    pub mode: Mode,
    /// Whether games that are not on the disk are listed at all.
    pub uninstalled: bool,
    /// Whether a game that is in a group is listed again in the bare stretch
    /// at the top.
    pub ungrouped_again: bool,
    /// Whether a game that is not on the disk is still listed under the group
    /// it belongs to — *pokazywanie niezainstalowanych w grupie
    /// zainstalowanych*. Off by default, which is the arrangement as
    /// described: an installed group is about what can be played.
    pub uninstalled_in_groups: bool,
}

impl Default for Showing {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            uninstalled: true,
            ungrouped_again: true,
            uninstalled_in_groups: false,
        }
    }
}

/// What stands over a stretch of games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heading {
    /// Nothing: the games at the top of the column, which is what a library
    /// looked like before any of this existed.
    None,
    /// One of the client's groups.
    Collection {
        id: String,
        name: String,
        /// The games under it, for the picture the heading is drawn with —
        /// a collage of what is in the group. See [`Section::cover`].
        ///
        /// Empty for a group with nothing in it: a group somebody made and
        /// has not filled yet is still a group, and a heading that refused to
        /// appear until it had something would be a group that could not be
        /// dragged anything into.
        cover: Vec<u32>,
    },
    /// The automatic group of installed games in no group at all.
    InstalledUngrouped,
    /// Everything that is not on the disk.
    Uninstalled,
}

/// One stretch of the column: a heading and the games under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub heading: Heading,
    /// The games under it, in the order they are drawn — the library's own
    /// order, which is installed first and each half by name.
    pub games: Vec<u32>,
    /// How deep the heading sits: 1 for a group, 2 for a subgroup of
    /// Uninstalled. The bare stretch at the top is depth 0 and has no heading.
    pub depth: u8,
}

/// The sections a library is drawn in, in the order they are drawn.
///
/// `games` is the whole library in its own order — installed first, each half
/// by name, which is the order every stretch here keeps — and `collections`
/// is what the client says its groups are. A game whose app id is in no
/// collection is in no group; one in two is in both, which is what Steam does
/// with it too.
pub fn sections(games: &[&Game], collections: &[Collection], showing: Showing) -> Vec<Section> {
    let listed: Vec<&Game> = games
        .iter()
        .copied()
        .filter(|game| showing.uninstalled || game.installed)
        .collect();
    let installed: Vec<&Game> = listed.iter().copied().filter(|game| game.installed).collect();

    // Which group each game is in, by app id. A game in two collections is in
    // both of them; the first one is the one its heading counts it under.
    let mut groups: Vec<(usize, Vec<u32>)> = collections
        .iter()
        .enumerate()
        .map(|(index, _)| (index, Vec::new()))
        .collect();
    for game in &listed {
        for (index, collection) in collections.iter().enumerate() {
            if collection.added.contains(&game.app_id) {
                groups[index].1.push(game.app_id);
            }
        }
    }

    let mut sections = Vec::new();
    match showing.mode {
        Mode::Classic => {
            sections.push(Section {
                heading: Heading::None,
                games: listed.iter().map(|game| game.app_id).collect(),
                depth: 0,
            });
            return sections;
        }
        // Simple and Mixed both open with the games that are in no group at
        // all; Compact opens with the groups, and everything with no group in
        // it lands in the two automatic ones below.
        Mode::Simple | Mode::Mixed => {
            let bare = installed
                .iter()
                .filter(|game| !in_any_group(collections, game))
                .map(|game| game.app_id)
                .collect::<Vec<u32>>();
            if !bare.is_empty() {
                sections.push(Section {
                    heading: Heading::None,
                    games: bare,
                    depth: 0,
                });
            }
        }
        Mode::Compact => {}
    }

    // The groups that have something to show: one with nothing installed in it
    // is a heading over an empty stretch, and an empty stretch is not a
    // section. What a group holds that is *not* installed is under Uninstalled
    // — that is the whole of what that heading is for.
    //
    // Simple draws none of them: it is the games in no group and Uninstalled,
    // which is the arrangement somebody who does not keep groups is offered.
    if matches!(showing.mode, Mode::Compact | Mode::Mixed) {
        for (index, held) in &groups {
            let collection = &collections[*index];
            let playable: Vec<u32> = installed
                .iter()
                .filter(|game| held.contains(&game.app_id))
                .map(|game| game.app_id)
                .collect();
            let shown = match showing.uninstalled_in_groups {
                true => held.clone(),
                false => playable.clone(),
            };
            if shown.is_empty() && !collection.editable() {
                continue;
            }
            if shown.is_empty() && playable.is_empty() {
                // A group somebody made and has not filled: drawn, so that there
                // is somewhere for the first game to be dragged to.
                sections.push(Section {
                    heading: Heading::Collection {
                        id: collection.id.clone(),
                        name: collection.name.clone(),
                        cover: Vec::new(),
                    },
                    games: Vec::new(),
                    depth: 1,
                });
                continue;
            }
            if shown.is_empty() {
                continue;
            }
            sections.push(Section {
                heading: Heading::Collection {
                    id: collection.id.clone(),
                    name: collection.name.clone(),
                    cover: shown.clone(),
                },
                games: shown,
                depth: 1,
            });
        }
    }

    // The automatic group of installed games in no group, under the groups
    // and over the uninstalled ones — the user's own place for it.
    //
    // Only where there are groups for it to stand under: a machine with none
    // at all would have the same games twice in a row, once bare and once
    // under a heading that says nothing the list above it has not said.
    let drew_a_group = sections.iter().any(|section| {
        matches!(section.heading, Heading::Collection { .. })
    });
    if showing.mode == Mode::Mixed && showing.ungrouped_again && drew_a_group {
        let bare = installed
            .iter()
            .filter(|game| !in_any_group(collections, game))
            .map(|game| game.app_id)
            .collect::<Vec<u32>>();
        if !bare.is_empty() {
            sections.push(Section {
                heading: Heading::InstalledUngrouped,
                games: bare,
                depth: 1,
            });
        }
    }

    // And everything not on the disk, under one heading, with the groups those
    // games belong to as its subgroups. A game that is in no group is listed
    // under the heading itself, above the subgroups, because it belongs to no
    // one of them.
    let missing: Vec<&Game> = listed.iter().copied().filter(|game| !game.installed).collect();
    if !missing.is_empty() {
        let bare: Vec<u32> = missing
            .iter()
            .filter(|game| !in_any_group(collections, game))
            .map(|game| game.app_id)
            .collect();
        let mut under: Vec<Section> = Vec::new();
        for (index, _) in &groups {
            let collection = &collections[*index];
            let held: Vec<u32> = missing
                .iter()
                .filter(|game| collection.added.contains(&game.app_id))
                .map(|game| game.app_id)
                .collect();
            if held.is_empty() {
                continue;
            }
            under.push(Section {
                heading: Heading::Collection {
                    id: collection.id.clone(),
                    name: collection.name.clone(),
                    cover: held.clone(),
                },
                games: held,
                depth: 2,
            });
        }
        sections.push(Section {
            heading: Heading::Uninstalled,
            games: bare,
            depth: 1,
        });
        sections.extend(under);
    }

    sections
}

/// Whether a game is in any of the client's groups at all.
fn in_any_group(collections: &[Collection], game: &Game) -> bool {
    collections
        .iter()
        .any(|collection| collection.added.contains(&game.app_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(app_id: u32, name: &str, installed: bool) -> Game {
        Game::invented(app_id, name.to_string(), installed)
    }

    fn collection(id: &str, name: &str, added: &[u32]) -> Collection {
        Collection {
            id: id.to_string(),
            name: name.to_string(),
            added: added.to_vec(),
            removed: Vec::new(),
            dynamic: false,
        }
    }

    /// The library the tests are about: three installed games — one in no
    /// group, two in one — and two that are not on the disk, one of them in
    /// the same group.
    fn library() -> Vec<Game> {
        vec![
            game(1, "Alone", true),
            game(2, "Bothy", true),
            game(3, "Cave", true),
            game(4, "Deep", false),
            game(5, "Empty", false),
        ]
    }

    fn collections() -> Vec<Collection> {
        vec![
            collection("uc-a", "Group A", &[2, 4]),
            collection("uc-b", "Group B", &[3]),
        ]
    }

    fn headings(sections: &[Section]) -> Vec<String> {
        sections
            .iter()
            .map(|section| match &section.heading {
                Heading::None => "(bare)".to_string(),
                Heading::Collection { name, .. } => name.clone(),
                Heading::InstalledUngrouped => "(installed, no group)".to_string(),
                Heading::Uninstalled => "(uninstalled)".to_string(),
            })
            .collect()
    }

    /// The arrangement the user described, in the order they described it:
    /// the games in no group, the groups, the automatic group of installed
    /// games in no group, and everything else last.
    #[test]
    fn mixed_puts_the_games_in_no_group_first_and_uninstalled_last() {
        let library = library();
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &collections(), Showing::default());
        assert_eq!(
            headings(&sections),
            vec![
                "(bare)",
                "Group A",
                "Group B",
                "(installed, no group)",
                "(uninstalled)",
                "Group A",
            ]
        );
        // The bare stretch is the installed games in no group — Alone — and
        // nothing else: a game in a group is under its group, and the same
        // game is not at the top twice.
        assert_eq!(sections[0].games, vec![1]);
        // Group A holds the installed Bothy and, under Uninstalled, the game
        // that is not on the disk.
        assert_eq!(sections[1].games, vec![2]);
        assert_eq!(sections[2].games, vec![3]);
        // The automatic group says the same thing as the top of the column.
        assert_eq!(sections[3].games, vec![1]);
        // Uninstalled: the game in no group first, then its subgroups.
        assert_eq!(sections[4].games, vec![5]);
        assert_eq!(sections[5].games, vec![4]);
        assert_eq!(sections[5].depth, 2, "a subgroup of Uninstalled");
    }

    /// Simple is the games in no group and Uninstalled: no groups of
    /// installed games at all.
    #[test]
    fn simple_leaves_out_the_groups_of_installed_games() {
        let showing = Showing {
            mode: Mode::Simple,
            ..Showing::default()
        };
        let library = library();
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &collections(), showing);
        assert_eq!(
            headings(&sections),
            vec!["(bare)", "(uninstalled)", "Group A"]
        );
        assert_eq!(sections[0].games, vec![1]);
        assert_eq!(sections[1].games, vec![5]);
        assert_eq!(sections[2].games, vec![4]);
    }

    /// Compact is the groups and Uninstalled: no bare stretch at the top.
    #[test]
    fn compact_leaves_out_the_games_in_no_group() {
        let showing = Showing {
            mode: Mode::Compact,
            ..Showing::default()
        };
        let library = library();
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &collections(), showing);
        assert_eq!(
            headings(&sections),
            vec!["Group A", "Group B", "(uninstalled)", "Group A"]
        );
        assert_eq!(sections[0].games, vec![2], "the installed half only");
        assert_eq!(sections[2].games, vec![5], "and no automatic group");
    }

    /// Classic is the column there has always been: every game, in the
    /// library's own order, and no headings.
    #[test]
    fn classic_is_the_flat_column() {
        let showing = Showing {
            mode: Mode::Classic,
            ..Showing::default()
        };
        let library = library();
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &collections(), showing);
        assert_eq!(headings(&sections), vec!["(bare)"]);
        assert_eq!(sections[0].games, vec![1, 2, 3, 4, 5]);
        assert_eq!(sections[0].depth, 0);
    }

    /// A game that is not on the disk is under Uninstalled — unless the user
    /// asked for it to stand under its own group too.
    #[test]
    fn an_uninstalled_game_is_under_its_group_only_when_asked() {
        let showing = Showing {
            uninstalled_in_groups: true,
            ..Showing::default()
        };
        let library = library();
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &collections(), showing);
        assert_eq!(sections[1].games, vec![2, 4], "the group now says both");
        assert_eq!(sections[3].games, vec![1], "and the automatic group is alone");
        // Uninstalled is still there, and still holds both of the missing
        // games: the toggle is about the groups above, not about that heading.
        assert_eq!(sections[4].games, vec![5]);
        assert_eq!(sections[5].games, vec![4]);
    }

    /// A game in no group is under the Uninstalled heading itself, above the
    /// subgroups, because it belongs to none of them.
    #[test]
    fn the_uninstalled_heading_holds_what_no_group_does() {
        let library = vec![game(7, "Nothing", false)];
        // No collections at all, so that the only heading that can be drawn is
        // the one this is about.
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &[], Showing::default());
        assert_eq!(headings(&sections), vec!["(uninstalled)"]);
        assert_eq!(sections[0].games, vec![7]);
    }

    /// A group somebody made and has not filled is still drawn: there has to
    /// be somewhere for the first game to be dragged to.
    #[test]
    fn an_empty_group_is_drawn() {
        let library = vec![game(1, "Alone", true)];
        let groups = vec![collection("uc-empty", "Empty", &[])];
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &groups, Showing::default());
        assert_eq!(
            headings(&sections),
            vec!["(bare)", "Empty", "(installed, no group)"]
        );
        assert!(sections[1].games.is_empty());
    }

    /// The client's own filters are not groups: Installed has no list of its
    /// own to draw, and a heading with nothing under it would be a press that
    /// opens nothing.
    #[test]
    fn the_clients_own_filters_are_not_drawn_as_groups() {
        let mut installed = collection("uc-installed", "Installed", &[]);
        installed.dynamic = true;
        let library = vec![game(1, "Alone", true), game(2, "Bothy", true)];
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &[installed], Showing::default());
        // The filter is skipped, and both games are in no group — and with no
        // group drawn at all, the automatic one is not drawn either: the bare
        // stretch above says the same thing, and a heading that repeated the
        // list under it would be a heading saying nothing.
        assert_eq!(headings(&sections), vec!["(bare)"]);
    }

    /// With the uninstalled games hidden, the headings that were only about
    /// them are gone too.
    #[test]
    fn hiding_the_uninstalled_games_takes_their_heading_with_them() {
        let showing = Showing {
            uninstalled: false,
            ..Showing::default()
        };
        let library = library();
        let games: Vec<&Game> = library.iter().collect();
        let sections = sections(&games, &collections(), showing);
        assert_eq!(
            headings(&sections),
            vec!["(bare)", "Group A", "Group B", "(installed, no group)"]
        );
        assert!(sections.iter().all(|section| section
            .games
            .iter()
            .all(|id| *id != 4 && *id != 5)));
    }
}
