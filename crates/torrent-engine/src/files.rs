//! Which file of a torrent to play.

use std::path::{Path, PathBuf};

const VIDEOS: [&str; 13] = [
    "mkv", "mp4", "m4v", "mov", "avi", "webm", "ts", "m2ts", "mpg", "mpeg", "wmv", "flv", "ogv",
];

/// The number of the file to play. `None` when there is no such video. Nothing but videos is
/// ever chosen, because a playlist could make the player open other files.
pub fn choose_file(
    files: &[(PathBuf, u64)],
    file_idx: Option<u32>,
    filename: Option<&str>,
) -> Option<usize> {
    if let Some(index) = file_idx {
        let index = usize::try_from(index).ok()?;
        return is_video(&files.get(index)?.0).then_some(index);
    }
    let videos = || {
        files
            .iter()
            .enumerate()
            .filter(|(_, (path, _))| is_video(path))
    };
    let wanted = filename.map(str::to_lowercase);
    let named = videos().find(|(_, (path, _))| wanted.is_some() && name(path) == wanted);
    named
        .or_else(|| videos().max_by_key(|(_, (_, size))| *size))
        .map(|(index, _)| index)
}

fn name(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().to_lowercase())
}

fn is_video(path: &Path) -> bool {
    let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    ending.is_some_and(|ending| VIDEOS.contains(&ending.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, u64)]) -> Vec<(PathBuf, u64)> {
        list.iter().map(|(n, size)| (n.into(), *size)).collect()
    }

    #[test]
    fn takes_the_numbered_file() {
        let files = files(&[("a.mkv", 9), ("b.txt", 1), ("c.MP4", 2)]);
        assert_eq!(choose_file(&files, Some(2), Some("a.mkv")), Some(2));
    }

    #[test]
    fn refuses_a_numbered_file_that_is_no_video() {
        for name in ["list.m3u", "x.edl", "a.exe", "sub.srt", "mkv", ".mkv"] {
            let files = files(&[("a.mkv", 9), (name, 1)]);
            assert_eq!(choose_file(&files, Some(1), None), None, "{name}");
        }
    }

    #[test]
    fn refuses_a_number_that_does_not_exist() {
        assert_eq!(choose_file(&files(&[("a.mkv", 9)]), Some(1), None), None);
    }

    #[test]
    fn finds_a_file_by_name_in_any_folder() {
        let files = files(&[("Show/S01/e1.mkv", 9), ("Show/S01/e3.mkv", 2)]);
        assert_eq!(choose_file(&files, None, Some("E3.MKV")), Some(1));
        // An unknown name is no reason to fail.
        assert_eq!(choose_file(&files, None, Some("other.mkv")), Some(0));
    }

    #[test]
    fn falls_back_to_the_largest_video() {
        let files = files(&[("a.iso", 99), ("b.rar", 98), ("c.mkv", 1), ("d.avi", 2)]);
        assert_eq!(choose_file(&files, None, None), Some(3));
        assert_eq!(choose_file(&files[..2], None, None), None);
    }
}
