use std::path::{Path, PathBuf};
use tauri::Url;

pub fn is_from_bridge(url: &Url, bridge: Option<&Url>) -> bool {
    let Some(bridge) = bridge else { return false };
    let origin = if url.scheme() == "blob" {
        match Url::parse(url.path()) {
            Ok(inner) => inner.origin(),
            Err(_) => return false,
        }
    } else {
        url.origin()
    };
    origin == bridge.origin()
}

const LONGEST_NAME: usize = 255;
const LONGEST_ENDING: usize = 32;

fn units(c: char) -> usize {
    if cfg!(target_os = "linux") {
        c.len_utf8()
    } else {
        c.len_utf16()
    }
}

fn length(text: &str) -> usize {
    text.chars().map(units).sum()
}

fn fitted(stem: &str, ending: &str) -> String {
    let room = LONGEST_NAME.saturating_sub(length(ending));
    if length(stem) <= room {
        return format!("{stem}{ending}");
    }
    let mut used = 0;
    let kept: String = stem
        .chars()
        .take_while(|c| {
            used += units(*c);
            used <= room
        })
        .collect();
    format!("{}{ending}", kept.trim_end())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Saved,
    Failed,
    NoFolder,
}

pub fn outcome_script(name: &str, outcome: Outcome) -> String {
    let detail = serde_json::json!({
        "name": name,
        "outcome": match outcome {
            Outcome::Saved => "saved",
            Outcome::Failed => "failed",
            Outcome::NoFolder => "no-folder",
        },
    });
    format!("window.dispatchEvent(new CustomEvent('mxr:download',{{detail:{detail}}}));")
}

pub fn file_name(path: Option<&Path>) -> String {
    path.and_then(Path::file_name)
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

pub fn destination(
    downloads: &Path,
    suggested: Option<&std::ffi::OsStr>,
    taken: impl Fn(&Path) -> bool,
) -> PathBuf {
    let name = suggested
        .map(Path::new)
        .and_then(Path::file_name)
        .map(Path::new)
        .filter(|name| !name.as_os_str().is_empty() && name.as_os_str() != "..")
        .unwrap_or_else(|| Path::new("attachment"));
    let whole = name.to_string_lossy();
    let (stem, ending) = match name.extension().map(|ext| ext.to_string_lossy()) {
        Some(ext) if length(&ext) <= LONGEST_ENDING => (
            name.file_stem()
                .unwrap_or(name.as_os_str())
                .to_string_lossy(),
            format!(".{ext}"),
        ),
        _ => (whole, String::new()),
    };
    let first = downloads.join(fitted(&stem, &ending));
    if !taken(&first) {
        return first;
    }
    (2..)
        .map(|n| downloads.join(fitted(&stem, &format!(" ({n}){ending}"))))
        .find(|candidate| !taken(candidate))
        .expect("an unbounded range always yields a free name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn only_bridge_blobs_and_files_may_download() {
        let bridge = u("http://mxr.localhost:42829");
        for ok in [
            "blob:http://mxr.localhost:42829/6f1d",
            "http://mxr.localhost:42829/api/v1/export",
        ] {
            assert!(is_from_bridge(&u(ok), Some(&bridge)), "{ok}");
        }
        for bad in [
            "blob:http://evil.example/6f1d",
            "blob:https://mxr.localhost:42829/6f1d",
            "https://example.com/file.zip",
            "http://mxr.localhost:9/x",
            "blob:nonsense",
        ] {
            assert!(!is_from_bridge(&u(bad), Some(&bridge)), "{bad}");
        }
        assert!(!is_from_bridge(
            &u("blob:http://mxr.localhost:42829/x"),
            None
        ));
    }

    #[test]
    fn uses_the_suggested_name_inside_downloads() {
        let dest = destination(Path::new("/d"), Some(OsStr::new("a.pdf")), |_| false);
        assert_eq!(dest, PathBuf::from("/d/a.pdf"));
    }

    #[test]
    fn strips_directories_from_the_suggested_name() {
        let dest = destination(Path::new("/d"), Some(OsStr::new("../../etc/x.txt")), |_| {
            false
        });
        assert_eq!(dest, PathBuf::from("/d/x.txt"));
        let dest = destination(Path::new("/d"), Some(OsStr::new("/abs/y.txt")), |_| false);
        assert_eq!(dest, PathBuf::from("/d/y.txt"));
    }

    #[test]
    fn falls_back_when_there_is_no_usable_name() {
        for suggested in [None, Some(OsStr::new("")), Some(OsStr::new(".."))] {
            assert_eq!(
                destination(Path::new("/d"), suggested, |_| false),
                PathBuf::from("/d/attachment")
            );
        }
    }

    #[test]
    fn a_name_too_long_for_a_file_keeps_its_ending() {
        let long = format!("{}.pdf", "a".repeat(312));
        let name = |path: PathBuf| path.file_name().unwrap().to_str().unwrap().to_owned();
        let first = name(destination(
            Path::new("/d"),
            Some(OsStr::new(&long)),
            |_| false,
        ));
        assert_eq!(length(&first), 255);
        assert!(first.ends_with("a.pdf"), "{first}");

        let second = name(destination(Path::new("/d"), Some(OsStr::new(&long)), |p| {
            p.ends_with(&first)
        }));
        assert_eq!(length(&second), 255);
        assert!(second.ends_with("a (2).pdf"), "{second}");

        let exact = "b".repeat(255);
        assert_eq!(
            name(destination(
                Path::new("/d"),
                Some(OsStr::new(&exact)),
                |_| false
            )),
            exact
        );
        let wide = format!("{}.txt", "\u{1F4C4}".repeat(200));
        assert!(
            length(&name(destination(
                Path::new("/d"),
                Some(OsStr::new(&wide)),
                |_| false
            ))) <= 255
        );
        let no_real_ending = format!("a.{}", "c".repeat(400));
        assert_eq!(
            length(&name(destination(
                Path::new("/d"),
                Some(OsStr::new(&no_real_ending)),
                |_| false
            ))),
            255
        );
    }

    #[test]
    fn a_name_cannot_leave_its_string() {
        for (outcome, word) in [
            (Outcome::Saved, "saved"),
            (Outcome::Failed, "failed"),
            (Outcome::NoFolder, "no-folder"),
        ] {
            assert_eq!(
                outcome_script("a\");alert(1);//", outcome),
                format!(
                    r#"window.dispatchEvent(new CustomEvent('mxr:download',{{detail:{{"name":"a\");alert(1);//","outcome":"{word}"}}}}));"#
                )
            );
        }
    }

    #[test]
    fn a_download_is_named_by_its_file() {
        assert_eq!(file_name(Some(Path::new("/d/a (2).pdf"))), "a (2).pdf");
        assert_eq!(file_name(None), "");
    }

    #[test]
    fn never_overwrites() {
        let taken = |p: &Path| p == Path::new("/d/a.pdf") || p == Path::new("/d/a (2).pdf");
        assert_eq!(
            destination(Path::new("/d"), Some(OsStr::new("a.pdf")), taken),
            PathBuf::from("/d/a (3).pdf")
        );
        let taken = |p: &Path| p == Path::new("/d/README");
        assert_eq!(
            destination(Path::new("/d"), Some(OsStr::new("README")), taken),
            PathBuf::from("/d/README (2)")
        );
    }
}
