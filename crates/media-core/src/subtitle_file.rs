//! Decides whether bytes are subtitles.
//!
//! The player opens many kinds of file, and some of them make it contact any server they
//! name. So only text that begins the way subtitles do ever reaches it.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
    MicroDvd,
}

impl SubtitleFormat {
    pub fn extension(self) -> &'static str {
        match self {
            SubtitleFormat::Srt => "srt",
            SubtitleFormat::Vtt => "vtt",
            SubtitleFormat::Ass => "ass",
            SubtitleFormat::MicroDvd => "sub",
        }
    }
}

/// Enough for the first lines, which decide it.
const LOOK_AT: usize = 4096;

pub fn recognise(bytes: &[u8]) -> Option<SubtitleFormat> {
    let start = first_text(&bytes[..bytes.len().min(LOOK_AT)]);
    let mut lines = start.split(['\r', '\n']).map(str::trim);
    let first = lines.find(|line| !line.is_empty())?;
    let lower = first.to_ascii_lowercase();
    if first.starts_with("WEBVTT") {
        Some(SubtitleFormat::Vtt)
    } else if lower.starts_with("[script info]") {
        Some(SubtitleFormat::Ass)
    } else if is_frame_line(first) {
        Some(SubtitleFormat::MicroDvd)
    } else if first.starts_with(|c: char| c.is_ascii_digit()) {
        let numbered = first.bytes().all(|b| b.is_ascii_digit());
        let times = if numbered {
            lines.find(|line| !line.is_empty())?
        } else {
            first
        };
        let starts_right = times.starts_with(|c: char| c.is_ascii_digit());
        (starts_right && times.contains("-->")).then_some(SubtitleFormat::Srt)
    } else {
        None
    }
}

/// Letters outside ASCII may come out wrong, but never decide anything.
fn first_text(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.chunks_exact(2).map(|b| unit([b[0], b[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// `{100}{200}Text`, counted in frames.
fn is_frame_line(line: &str) -> bool {
    let number = |text: &str| -> Option<usize> {
        let (digits, _) = text.strip_prefix('{')?.split_once('}')?;
        let right = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        right.then_some(digits.len() + 2)
    };
    number(line).is_some_and(|end| number(&line[end..]).is_some())
}

#[cfg(test)]
mod tests {
    use super::{SubtitleFormat::*, recognise};

    #[test]
    fn recognises_each_format() {
        let known: [(&[u8], _); 11] = [
            (b"1\n00:00:01,000 --> 00:00:02,000\nHi\n", Srt),
            (
                b"\xef\xbb\xbf1\r\n00:00:01,000 --> 00:00:02,000\r\nHi\r\n",
                Srt,
            ),
            (b"\n\r\n  \n12\n00:00:01,000 --> 00:00:02,000\nHi", Srt),
            (b"00:00:01,000 --> 00:00:02,000\nNo numbers", Srt),
            (b"1 \r00:00:01,000 --> 00:00:02,000\rOld line ends", Srt),
            (b"1\n00:00:01,000 --> 00:00:02,000\nCaf\xe9", Srt),
            (b"WEBVTT\n\n00:01.000 --> 00:02.000\nHi", Vtt),
            (b"\xef\xbb\xbfWEBVTT - Title\n", Vtt),
            (b"[Script Info]\r\nTitle: x\r\n", Ass),
            (b"\xef\xbb\xbf[script info]\n", Ass),
            (b"{100}{200}Hi|there\n", MicroDvd),
        ];
        for (bytes, expected) in known {
            let text = String::from_utf8_lossy(bytes);
            assert_eq!(recognise(bytes), Some(expected), "{text:?}");
        }
    }

    #[test]
    fn recognises_wide_text() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\nHi";
        let little = text.encode_utf16().flat_map(u16::to_le_bytes);
        let little: Vec<u8> = [0xff, 0xfe].into_iter().chain(little).collect();
        assert_eq!(recognise(&little), Some(Srt));
        let big = text.encode_utf16().flat_map(u16::to_be_bytes);
        let big: Vec<u8> = [0xfe, 0xff].into_iter().chain(big).collect();
        assert_eq!(recognise(&big), Some(Srt));
    }

    #[test]
    fn refuses_everything_else() {
        let refused: [&[u8]; 14] = [
            b"",
            b"\n\n",
            b"# mpv EDL v0\nhttp://a.example/x\n",
            b"# mpv EDL v0\n1\n00:00:01,000 --> 00:00:02,000\n",
            b"# mpv EDL v0 -->\nhttp://a.example/x\n",
            b"#EXTM3U\nhttp://a.example/x\n",
            b"[playlist]\nFile1=http://a.example/x\n",
            b"<html><body>1 --> 2</body></html>",
            b"\x1f\x8b\x08\x00-->",
            b"\x1a\x45\xdf\xa3",
            b"1\nhttp://a.example/x\n",
            b"{\"error\": \"-->\"}",
            b"{100}Hi",
            b"http://a.example/x --> y",
        ];
        for bytes in refused {
            assert_eq!(
                recognise(bytes),
                None,
                "{:?}",
                String::from_utf8_lossy(bytes)
            );
        }
    }
}
