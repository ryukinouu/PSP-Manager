//! The command line. People start the app without one; these are for trying it out and for
//! the tests.
//!
//! - `--stick FOLDER`: use this folder as the memory stick, and look for no other.
//! - `--drop PATH` (any number): plan these as if they had been dropped on the window.
//! - `--offscreen`: open the window where it cannot be seen (for automated runs). Not on Wayland,
//!   where the desktop places windows and a window cannot place itself.

use std::path::PathBuf;

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub stick: Option<PathBuf>,
    pub drops: Vec<String>,
    pub offscreen: bool,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Args {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stick" => parsed.stick = args.next().map(PathBuf::from),
            "--drop" => parsed.drops.extend(args.next()),
            "--offscreen" => parsed.offscreen = true,
            _ => {}
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_knows_and_skips_the_rest() {
        let args = ["--stick", "C:\\stand-in", "--what", "--drop", "a.iso", "--drop", "b", "--offscreen", "--drop"];
        let parsed = parse(args.map(String::from));
        assert_eq!(parsed, Args { stick: Some("C:\\stand-in".into()), drops: vec!["a.iso".into(), "b".into()], offscreen: true });
        assert_eq!(parse(Vec::new()), Args::default());
    }
}
