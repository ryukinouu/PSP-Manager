//! What Raven Suite is told: the games on the memory stick that was read last, so that it can
//! offer them when it shows on Discord what is being played. They are written to `games.json` in
//! the folder Raven Suite keeps its settings in (`settings::raven_suite`), where Raven Suite
//! reads them; nothing is sent anywhere.
//!
//! ```json
//! { "v": 1, "at": 1797200000, "games": [ { "id": "ULUS10391", "title": "Monster Hunter Freedom Unite" } ] }
//! ```
//!
//! `at` is when the file was written, in seconds since 1970. Each game is there once, under its
//! product code without the hyphen, and the games are in the order of their titles. The file is
//! written only where Raven Suite's folder is (without Raven Suite nobody reads it), and only
//! when it does not hold these games already.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::library::Item;

/// The file's name in Raven Suite's folder.
const FILE: &str = "games.json";
/// The file's layout, its `v`.
const VERSION: u32 = 1;
/// More games than a memory stick holds; a longer list is cut here.
const MOST: usize = 2000;

/// One game, as Raven Suite reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// Its product code: four capital letters and five digits, `ULUS10391`.
    pub id: String,
    pub title: String,
}

/// The file as it is written.
#[derive(Serialize, Deserialize)]
struct List {
    v: u32,
    at: u64,
    games: Vec<Game>,
}

/// A product code the way Raven Suite names a game by it: four capital letters and five digits,
/// `ULUS10391`. The same code with a hyphen (`ULUS-10391`) or in small letters is that code;
/// anything else (a folder's name, a code of another shape) is none.
pub fn code(text: &str) -> Option<String> {
    let (letters, digits) = text.trim().split_at_checked(4)?;
    let digits = digits.strip_prefix('-').unwrap_or(digits);
    let shaped = letters.bytes().all(|b| b.is_ascii_alphabetic()) && digits.len() == 5 && digits.bytes().all(|b| b.is_ascii_digit());
    shaped.then(|| format!("{}{digits}", letters.to_ascii_uppercase()))
}

/// The games of a stick for Raven Suite, from the list of the Games page (where an item's second
/// line is the game's code): those with a product code and a title, each code once (the first in
/// the list), in the order of their titles, and `MOST` of them at most.
pub fn games(items: &[Item]) -> Vec<Game> {
    let mut seen = HashSet::new();
    let mut games: Vec<Game> = items
        .iter()
        .filter_map(|item| {
            let title = item.title.trim();
            let id = code(&item.detail).filter(|_| !title.is_empty())?;
            seen.insert(id.clone()).then(|| Game { id, title: title.to_string() })
        })
        .collect();
    games.sort_by_cached_key(|game| (game.title.to_lowercase(), game.id.clone()));
    games.truncate(MOST);
    games
}

/// The games the file in `folder` holds; `None` if there is no file, or it is not one in this
/// layout.
fn held(folder: &Path) -> Option<Vec<Game>> {
    let text = std::fs::read_to_string(folder.join(FILE)).ok()?;
    let list: List = serde_json::from_str(&text).ok()?;
    (list.v == VERSION).then_some(list.games)
}

/// Writes `games` to the file in `folder` (Raven Suite's) as written at `at`, in seconds since
/// 1970, and says whether it did. Nothing is written where the folder is not there (Raven Suite
/// was never installed; the folder is not made), nor where the file holds these games already.
pub fn write(folder: &Path, games: &[Game], at: u64) -> io::Result<bool> {
    if !folder.is_dir() || held(folder).as_deref() == Some(games) {
        return Ok(false);
    }
    let text = serde_json::to_string(&List { v: VERSION, at, games: games.to_vec() }).map_err(io::Error::other)?;
    // Written beside the file and moved over it, so Raven Suite never reads half a file.
    let new = folder.join(format!("{FILE}.tmp"));
    std::fs::write(&new, text)?;
    std::fs::rename(&new, folder.join(FILE)).inspect_err(|_| drop(std::fs::remove_file(&new)))?;
    Ok(true)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_secs()).unwrap_or(0)
}

/// Starts the thread that writes the lists sent to it into `folder`, Raven Suite's, one after
/// the other. A thread of its own, so that showing a stick never waits for it; and whatever
/// goes wrong there is left at that, because nothing in the app needs the file. Without a
/// folder, or if the thread does not start, what is sent goes nowhere.
pub fn writer(folder: Option<PathBuf>) -> Sender<Vec<Game>> {
    let (send, lists) = mpsc::channel::<Vec<Game>>();
    if let Some(folder) = folder {
        let _ = std::thread::Builder::new().spawn(move || {
            for games in lists {
                let _ = write(&folder, &games, now());
            }
        });
    }
    send
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{put, scratch};
    use std::time::{Duration, Instant};

    fn game(id: &str, title: &str) -> Game {
        Game { id: id.into(), title: title.into() }
    }

    /// An entry of the Games page: its title and its second line.
    fn item(title: &str, detail: &str) -> Item {
        Item { title: title.into(), detail: detail.into(), ..Item::default() }
    }

    fn text(folder: &Path) -> String {
        std::fs::read_to_string(folder.join(FILE)).unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_product_code_is_four_capital_letters_and_five_digits() {
        assert_eq!(code("ULUS10391").as_deref(), Some("ULUS10391"));
        assert_eq!(code("ULUS-10391").as_deref(), Some("ULUS10391"));
        assert_eq!(code(" npjh50465\n").as_deref(), Some("NPJH50465"));
        assert_eq!(code("SLUS00594").as_deref(), Some("SLUS00594"));
        // Too short, too long, two hyphens or one elsewhere, a digit among the letters and a letter
        // among the digits, letters and digits that are not the plain ones, a folder's name.
        for other in ["", "ULUS1039", "ULUS103910", "ULUS--10391", "ULU-S10391", "ULU510391", "ULUS1039A", "ÜLUS10391", "ULUé10391", "ULUS１０３９１", "PocketPaint"] {
            assert_eq!(code(other), None, "{other}");
        }
    }

    #[test]
    fn the_games_with_a_code_and_a_title_are_listed_once_by_title() {
        let page = [
            item("amber Quest", "ULES-01432"),
            item("Crash Racer", "SLUS00594"),
            item("  Lumen Drift ", "ULUS10041"),
            // The same game twice (an ISO and its patched copy): the first of them.
            item("Lumen Drift (patched)", "ULUS10041"),
            // No code, as a game whose PARAM.SFO could not be read; a folder's name; no title.
            item("unknown", ""),
            item("Store Game", "MyGames"),
            item("  ", "ULJM05500"),
            item("Zed", "ulus10336"),
            // Another release of a game that is there, under the same title: by its code.
            item("Amber Quest", "ULUS10999"),
        ];
        assert_eq!(
            games(&page),
            [game("ULES01432", "amber Quest"), game("ULUS10999", "Amber Quest"), game("SLUS00594", "Crash Racer"), game("ULUS10041", "Lumen Drift"), game("ULUS10336", "Zed")]
        );
        assert!(games(&[]).is_empty());

        // More games than anyone has: the first by title are kept.
        let many: Vec<Item> = (0..MOST + 50).rev().map(|n| item(&format!("Game {n:05}"), &format!("ULUS{n:05}"))).collect();
        let kept = games(&many);
        assert_eq!(kept.len(), MOST);
        assert_eq!((kept[0].clone(), kept[MOST - 1].clone()), (game("ULUS00000", "Game 00000"), game("ULUS01999", "Game 01999")));
    }

    #[test]
    fn the_file_is_written_when_its_games_change() {
        let folder = scratch("share-write");
        let list = [game("ULUS10391", "Monster Hunter Freedom Unite"), game("ULJM05500", "星の道 \"Star Road\"")];

        assert!(write(&folder, &list, 1_797_200_000).unwrap());
        assert_eq!(
            text(&folder),
            r#"{"v":1,"at":1797200000,"games":[{"id":"ULUS10391","title":"Monster Hunter Freedom Unite"},{"id":"ULJM05500","title":"星の道 \"Star Road\""}]}"#
        );
        assert_eq!(names(&folder), [FILE], "nothing is left beside the file");

        // The same games again, later: the file stays as it was written the first time.
        assert!(!write(&folder, &list, 1_797_200_060).unwrap());
        assert!(text(&folder).contains(r#""at":1797200000"#));
        // Fewer games, another title for one, none at all: written.
        assert!(write(&folder, &list[..1], 1_797_200_120).unwrap());
        assert_eq!(text(&folder), r#"{"v":1,"at":1797200120,"games":[{"id":"ULUS10391","title":"Monster Hunter Freedom Unite"}]}"#);
        assert!(write(&folder, &[game("ULUS10391", "Monster Hunter Freedom Unite (EU)")], 1).unwrap());
        assert!(write(&folder, &[], 2).unwrap());
        assert_eq!(text(&folder), r#"{"v":1,"at":2,"games":[]}"#);
        assert!(!write(&folder, &[], 3).unwrap());

        // A file that is not in this layout, or is damaged, is written anew.
        for other in [r#"{"v":2,"at":5,"games":[]}"#, r#"{"v":1,"at":5,"games":[{"id":"ULUS10391"}]}"#, "{\"v\":1,\"at\":5,\"ga", ""] {
            put(&folder, FILE, other.as_bytes());
            assert!(write(&folder, &[], 4).unwrap(), "{other}");
            assert_eq!(text(&folder), r#"{"v":1,"at":4,"games":[]}"#);
        }
        // One with more in it than this version writes still holds its games.
        put(&folder, FILE, br#"{ "v": 1, "at": 5, "by": "PSP-Manager", "games": [ { "id": "ULUS10391", "title": "Monster Hunter Freedom Unite", "icon": true } ] }"#);
        assert!(!write(&folder, &list[..1], 6).unwrap());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_written_where_raven_suite_is_not() {
        let base = scratch("share-absent");
        let folder = base.join("Raven Suite");
        assert!(!write(&folder, &[game("ULUS10391", "Monster Hunter Freedom Unite")], 1).unwrap());
        assert!(!folder.exists(), "the folder is not made");
        // A file of that name is no folder either.
        put(&base, "Raven Suite", b"");
        assert!(!write(&folder, &[], 1).unwrap());
        assert_eq!(names(&base), ["Raven Suite"]);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_replaced_is_left_alone() {
        let folder = scratch("share-refused");
        // A folder where the file belongs: nothing can be moved over it.
        std::fs::create_dir(folder.join(FILE)).unwrap();
        assert!(write(&folder, &[game("ULUS10391", "Monster Hunter Freedom Unite")], 1).is_err());
        assert_eq!(names(&folder), [FILE], "what was written beside it is taken away again");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn lists_are_written_on_a_thread_of_their_own_in_the_order_sent() {
        let folder = scratch("share-thread");
        let before = now();
        let lists = writer(Some(folder.clone()));
        let last = vec![game("ULES01432", "Amber Quest"), game("ULUS10041", "Lumen Drift")];
        lists.send(vec![game("ULUS10041", "Lumen Drift")]).unwrap();
        lists.send(Vec::new()).unwrap();
        lists.send(last.clone()).unwrap();
        let start = Instant::now();
        while held(&folder).as_ref() != Some(&last) {
            assert!(start.elapsed() < Duration::from_secs(20), "the last list sent is written");
            std::thread::sleep(Duration::from_millis(10));
        }
        let list: List = serde_json::from_str(&text(&folder)).unwrap();
        assert!(list.v == VERSION && list.at >= before && list.at <= now(), "written with the time it was");

        // Without a folder for Raven Suite, what is sent goes nowhere.
        assert!(writer(None).send(last).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
