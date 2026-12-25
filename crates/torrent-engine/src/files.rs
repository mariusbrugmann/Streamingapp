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

/// How much of a file shows whether it is a video, in bytes.
pub const START: usize = 512;

/// The player goes by what is in a file and not by its name, so a playlist that is called a
/// video would still make it open other addresses.
pub fn starts_like_a_video(start: &[u8]) -> bool {
    let at = |place: usize, bytes: &[u8]| start.get(place..).is_some_and(|s| s.starts_with(bytes));
    let matroska = at(0, &[0x1A, 0x45, 0xDF, 0xA3]);
    let mp4 = [
        b"ftyp", b"moov", b"mdat", b"free", b"skip", b"wide", b"pnot",
    ];
    let mp4 = mp4.iter().any(|kind| at(4, *kind));
    let avi = at(0, b"RIFF") && at(8, b"AVI");
    let windows_media = at(0, &[0x30, 0x26, 0xB2, 0x75]);
    let mpeg = at(0, &[0, 0, 1, 0xBA]) || at(0, &[0, 0, 1, 0xB3]);
    // Packets of 188 bytes that each start with the same byte. On discs, 4 more come first.
    let packets = |first: usize, length: usize| (0..2).all(|n| at(first + n * length, b"G"));
    let transport = packets(0, 188) || packets(4, 192);
    matroska || mp4 || avi || windows_media || mpeg || transport || at(0, b"FLV") || at(0, b"OggS")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_start_of_a_video() {
        let packets = |first: usize, length: usize| {
            let mut start = vec![0; START];
            start[first] = b'G';
            start[first + length] = b'G';
            start
        };
        for start in [
            b"\x1A\x45\xDF\xA3".to_vec(),
            b"\0\0\0\x20ftypisom".to_vec(),
            b"RIFF\x01\x02\x03\x04AVI LIST".to_vec(),
            b"\x30\x26\xB2\x75\x8E".to_vec(),
            b"\0\0\x01\xBA".to_vec(),
            b"FLV\x01".to_vec(),
            b"OggS".to_vec(),
            packets(0, 188),
            packets(4, 192),
        ] {
            assert!(starts_like_a_video(&start), "{start:?}");
        }
    }

    #[test]
    fn knows_what_is_no_video() {
        for text in [
            "",
            "#EXTM3U\nhttp://a.example/x",
            "[playlist]\nFile1=http://a.example/x",
            "# mpv EDL v0\nhttp://a.example/x",
            "ffconcat version 1.0",
            "RIFF1234WAVE",
            "Good news: http://a.example/x",
            "http://a.example/x",
        ] {
            let mut start = text.as_bytes().to_vec();
            assert!(!starts_like_a_video(&start), "{text}");
            start.resize(START, 0);
            assert!(!starts_like_a_video(&start), "{text}");
        }
    }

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
