//! Recognises starts from what the screen shows and when the mouse was pressed.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// The clip is this and nothing else. No interface should have it over most of the screen.
pub const CLIP: Rgb = Rgb(255, 0, 255);
/// Films store colours less exactly than screens.
const TOLERANCE: u8 = 60;
/// Of 9, because buttons and text may cover some.
const NEEDED: usize = 6;
/// Milliseconds without the clip before the next start can count.
const GONE: u64 = 1000;

fn is_clip(colours: &[Rgb; 9]) -> bool {
    let near = |colour: &&Rgb| {
        [(colour.0, CLIP.0), (colour.1, CLIP.1), (colour.2, CLIP.2)]
            .iter()
            .all(|(seen, wanted)| seen.abs_diff(*wanted) <= TOLERANCE)
    };
    colours.iter().filter(near).count() >= NEEDED
}

/// Turns samples of the screen into the length of each start.
#[derive(Default)]
pub struct Watch {
    clicked: Option<u64>,
    /// When the clip was last on the screen.
    shown: Option<u64>,
}

impl Watch {
    /// `now` is when the colours were looked at, and `clicked` the last click since the sample
    /// before, both in milliseconds. Returns a start at the first sample that shows its picture.
    pub fn sample(&mut self, now: u64, clicked: Option<u64>, colours: &[Rgb; 9]) -> Option<u32> {
        self.clicked = clicked.or(self.clicked);
        if !is_clip(colours) {
            return None;
        }
        let new = self.shown.is_none_or(|shown| now - shown >= GONE);
        self.shown = Some(now);
        if !new {
            return None;
        }
        let clicked = self.clicked.take()?;
        u32::try_from(now.checked_sub(clicked)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: [Rgb; 9] = [Rgb(17, 17, 20); 9];
    const PICTURE: [Rgb; 9] = [Rgb(248, 6, 250); 9];

    /// Feeds one sample every 5 ms until `until`, with clicks at the given times.
    fn run(watch: &mut Watch, until: u64, clicks: &[u64], shows: fn(u64) -> [Rgb; 9]) -> Vec<u32> {
        (0..until / 5)
            .map(|n| n * 5)
            .filter_map(|now| watch.sample(now, clicks.contains(&now).then_some(now), &shows(now)))
            .collect()
    }

    #[test]
    fn runs_from_the_last_click_to_the_first_picture() {
        let shows = |now| if now >= 900 { PICTURE } else { DARK };
        let starts = run(&mut Watch::default(), 3000, &[100, 400], shows);
        assert_eq!(starts, [500]);
    }

    #[test]
    fn a_click_between_two_looks_counts_from_its_own_moment() {
        let mut watch = Watch::default();
        assert_eq!(watch.sample(100, None, &DARK), None);
        assert_eq!(watch.sample(250, Some(130), &DARK), None);
        assert_eq!(watch.sample(400, None, &PICTURE), Some(270));
    }

    #[test]
    fn needs_six_of_nine_points() {
        let partly = |count: usize| {
            let mut colours = DARK;
            colours[..count].copy_from_slice(&PICTURE[..count]);
            colours
        };
        let mut watch = Watch::default();
        assert_eq!(watch.sample(0, Some(0), &DARK), None);
        assert_eq!(watch.sample(5, None, &partly(5)), None);
        assert_eq!(watch.sample(10, None, &partly(6)), Some(10));
    }

    #[test]
    fn a_click_that_leads_nowhere_is_not_a_start() {
        assert!(run(&mut Watch::default(), 5000, &[100, 200], |_| DARK).is_empty());
        // And a picture that nobody clicked for is none either.
        assert!(run(&mut Watch::default(), 5000, &[], |_| PICTURE).is_empty());
    }

    #[test]
    fn a_flash_of_another_colour_is_no_picture() {
        let shows = |now| match now {
            300..350 => [Rgb(255, 255, 255); 9],
            350..400 => [Rgb(120, 60, 240); 9],
            800.. => PICTURE,
            _ => DARK,
        };
        assert_eq!(run(&mut Watch::default(), 2000, &[100], shows), [700]);
    }

    #[test]
    fn the_next_start_counts_after_the_picture_was_gone_for_a_second() {
        // Gone at 1000 for half a second, and at 2000 for a second and a half.
        let shows = |now| match now {
            500..1000 | 1500..2000 | 3500.. => PICTURE,
            _ => DARK,
        };
        let starts = run(&mut Watch::default(), 5000, &[100, 1200, 3100], shows);
        assert_eq!(starts, [400, 400]);
    }
}
