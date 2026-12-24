//! What to resume, and what comes next. Decides from saved data only.

use std::cmp::Reverse;

use crate::{
    library::{SavedTitle, WatchState},
    model::Video,
    playback::choose::{first_video, is_released, next_video, number, video_label},
};

/// The rest is usually the credits.
pub const WATCHED_SHARE: f64 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    New,
    InProgress,
    /// Every released episode, apart from specials.
    Watched,
}

/// What to offer for continuing a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpNext {
    pub video_id: String,
    /// The episode, if the title has several.
    pub label: Option<String>,
    /// Missing for an episode that was not started yet.
    pub watch: Option<WatchState>,
    /// When the title was last watched.
    pub at: i64,
}

pub fn is_finished(position_ms: u64, duration_ms: Option<u64>) -> bool {
    duration_ms.is_some_and(|all| all > 0 && position_ms as f64 >= all as f64 * WATCHED_SHARE)
}

/// Where to start this video: zero unless it is partly watched.
pub fn resume_ms(watch: &[WatchState], video_id: &str) -> u64 {
    let state = watch.iter().find(|state| state.video_id == video_id);
    state.map_or(0, |state| state.position_ms)
}

/// The episode a series opens with. `today` is written `YYYY-MM-DD`.
pub fn video_to_open<'a>(
    videos: &'a [Video],
    watch: &[WatchState],
    today: &str,
) -> Option<&'a Video> {
    let find = |id: &str| videos.iter().find(|video| video.id == id);
    let known: Vec<&WatchState> = watch
        .iter()
        .filter(|s| find(&s.video_id).is_some())
        .collect();
    let latest = latest(&known, videos);
    let started = latest.filter(|state| state.position_ms > 0);
    started
        .and_then(|state| find(&state.video_id))
        .or_else(|| next_unwatched(videos, watch, latest?, today))
        .or_else(|| first_video(videos, today))
}

pub fn progress(title: &SavedTitle, today: &str) -> Progress {
    let (videos, watch) = (&title.info.videos, &title.watch);
    let done = if videos.len() > 1 {
        let story = story(videos, today);
        !story.is_empty() && story.iter().all(|video| is_watched(watch, &video.id))
    } else {
        watch
            .iter()
            .any(|state| state.watched && state.position_ms == 0)
    };
    match (done, watch.is_empty()) {
        (true, _) => Progress::Watched,
        (false, false) => Progress::InProgress,
        (false, true) => Progress::New,
    }
}

/// `None` when the title was hidden since, or nothing is left to watch.
pub fn up_next(title: &SavedTitle, today: &str) -> Option<UpNext> {
    let (videos, watch) = (&title.info.videos, &title.watch);
    let latest = latest(&watch.iter().collect::<Vec<_>>(), videos)?;
    if title.hidden_at.is_some_and(|at| latest.updated_at <= at) {
        return None;
    }
    let label = |id: &str| {
        let video = videos
            .iter()
            .find(|video| videos.len() > 1 && video.id == id);
        video.map(video_label)
    };
    if latest.position_ms > 0 {
        return Some(UpNext {
            video_id: latest.video_id.clone(),
            label: label(&latest.video_id),
            watch: Some(latest.clone()),
            at: latest.updated_at,
        });
    }
    let next = next_unwatched(videos, watch, latest, today)?;
    Some(UpNext {
        video_id: next.id.clone(),
        label: label(&next.id),
        watch: watch
            .iter()
            .find(|state| state.video_id == next.id)
            .cloned(),
        at: latest.updated_at,
    })
}

fn is_watched(watch: &[WatchState], video_id: &str) -> bool {
    watch
        .iter()
        .any(|state| state.watched && state.video_id == video_id)
}

/// Marking a season gives every episode the same time, so then the last episode counts.
fn latest<'a>(watch: &[&'a WatchState], videos: &[Video]) -> Option<&'a WatchState> {
    let place = |id: &str| number(videos.iter().find(|video| video.id == id)?);
    let key = |state: &&&WatchState| (state.updated_at, place(&state.video_id));
    watch.iter().max_by_key(key).copied()
}

/// The first unwatched episode after this one, else the first unwatched one of all.
fn next_unwatched<'a>(
    videos: &'a [Video],
    watch: &[WatchState],
    after: &WatchState,
    today: &str,
) -> Option<&'a Video> {
    let later = std::iter::successors(next_video(videos, &after.video_id, today), |video| {
        next_video(videos, &video.id, today)
    });
    let unwatched = |video: &&Video| !is_watched(watch, &video.id);
    // Each step goes forward, except in a list that names an episode twice.
    let mut later = later.take(videos.len());
    later
        .find(unwatched)
        .or_else(|| story(videos, today).into_iter().find(unwatched))
}

/// Released episodes in order, without specials unless there is nothing else.
fn story<'a>(videos: &'a [Video], today: &str) -> Vec<&'a Video> {
    let mut released: Vec<&Video> = videos.iter().filter(|v| is_released(v, today)).collect();
    if released.iter().any(|video| video.season != Some(0)) {
        released.retain(|video| video.season != Some(0));
    }
    released.sort_by_key(|video| (Reverse(number(video).is_some()), number(video)));
    released
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::TitleInfo, model::PosterShape};

    const TODAY: &str = "2026-01-01";
    const MINUTE: u64 = 60_000;

    fn video(id: &str) -> Video {
        // "s1e2" is season 1, episode 2.
        let (season, episode) = id[1..].split_once('e').unwrap();
        Video {
            id: id.into(),
            title: "Title".into(),
            season: season.parse().ok(),
            episode: episode.parse().ok(),
            released: Some("2020-01-01".into()),
            thumbnail: None,
            overview: None,
            streams: None,
        }
    }

    fn videos(ids: &[&str]) -> Vec<Video> {
        ids.iter().map(|id| video(id)).collect()
    }

    fn state(id: &str, position_ms: u64, watched: bool, updated_at: i64) -> WatchState {
        WatchState {
            video_id: id.into(),
            position_ms,
            duration_ms: Some(100 * MINUTE),
            watched,
            updated_at,
        }
    }

    fn seen(ids: &[&str], at: i64) -> Vec<WatchState> {
        ids.iter().map(|id| state(id, 0, true, at)).collect()
    }

    fn title(ids: &[&str], watch: Vec<WatchState>) -> SavedTitle {
        SavedTitle {
            info: TitleInfo {
                kind: "series".into(),
                id: "x".into(),
                name: "X".into(),
                release_info: None,
                poster: None,
                poster_shape: PosterShape::Poster,
                videos: videos(ids),
            },
            added_at: None,
            hidden_at: None,
            watch,
        }
    }

    fn opens(videos: &[Video], watch: &[WatchState]) -> String {
        video_to_open(videos, watch, TODAY).unwrap().id.clone()
    }

    #[test]
    fn finished_at_90_percent() {
        assert!(is_finished(90, Some(100)));
        assert!(!is_finished(89, Some(100)));
        assert!(!is_finished(90, None) && !is_finished(0, Some(0)));
    }

    #[test]
    fn resumes_only_what_was_started() {
        let watch = [state("s1e1", 5, false, 1), state("s1e2", 0, true, 1)];
        let at = |id| resume_ms(&watch, id);
        assert_eq!((at("s1e1"), at("s1e2"), at("s1e3")), (5, 0, 0));
    }

    #[test]
    fn opens_the_first_of_an_unwatched_series() {
        assert_eq!(opens(&videos(&["s0e1", "s1e2", "s1e1"]), &[]), "s1e1");
    }

    #[test]
    fn opens_the_episode_in_progress() {
        let watch = [
            state("s1e1", 0, true, 1),
            state("s1e2", 5 * MINUTE, false, 2),
        ];
        assert_eq!(opens(&videos(&["s1e1", "s1e2", "s1e3"]), &watch), "s1e2");
    }

    #[test]
    fn opens_the_one_after_the_last_watched() {
        let all = videos(&["s1e1", "s1e2", "s1e3", "s1e4", "s2e1"]);
        let watch = seen(&["s1e3", "s1e1", "s1e2"], 5);
        assert_eq!(opens(&all, &watch), "s1e4");
    }

    #[test]
    fn skips_watched_and_unreleased() {
        let mut all = videos(&["s1e1", "s1e2", "s1e3", "s1e4"]);
        all[3].released = Some("2999-01-01".into());
        let mut watch = seen(&["s1e1"], 1);
        watch.extend(seen(&["s1e3"], 2));
        assert_eq!(opens(&all, &watch), "s1e2");
        // The next one was watched out of order.
        let mut watch = seen(&["s1e2"], 1);
        watch.extend(seen(&["s1e1"], 2));
        assert_eq!(opens(&videos(&["s1e1", "s1e2", "s1e3"]), &watch), "s1e3");
    }

    #[test]
    fn opens_the_first_when_all_are_watched() {
        assert_eq!(
            opens(&videos(&["s1e1", "s1e2"]), &seen(&["s1e1", "s1e2"], 1)),
            "s1e1"
        );
    }

    #[test]
    fn specials_do_not_come_next() {
        let all = videos(&["s0e1", "s1e1", "s1e2"]);
        assert_eq!(opens(&all, &seen(&["s1e1", "s1e2"], 1)), "s1e1");
    }

    #[test]
    fn a_film_is_up_next_only_when_started() {
        let film = |watch| up_next(&title(&[], watch), TODAY);
        assert_eq!(film(vec![]), None);
        assert_eq!(film(seen(&["x"], 1)), None);
        let started = state("x", 5 * MINUTE, false, 3);
        let next = film(vec![started.clone()]).unwrap();
        assert_eq!(
            (next.video_id.as_str(), next.label, next.at),
            ("x", None, 3)
        );
        assert_eq!(next.watch, Some(started));
    }

    #[test]
    fn a_series_continues_after_an_episode() {
        let next = up_next(&title(&["s1e1", "s1e2"], seen(&["s1e1"], 4)), TODAY).unwrap();
        assert_eq!(next.video_id, "s1e2");
        assert_eq!(next.label.as_deref(), Some("S1 E2 · Title"));
        assert_eq!((next.watch, next.at), (None, 4));
        let all = title(&["s1e1", "s1e2"], seen(&["s1e1", "s1e2"], 4));
        assert_eq!(up_next(&all, TODAY), None);
    }

    #[test]
    fn a_hidden_title_returns_when_watched_again() {
        let mut film = title(&[], vec![state("x", MINUTE, false, 5)]);
        film.hidden_at = Some(10);
        assert_eq!(up_next(&film, TODAY), None);
        film.watch[0].updated_at = 11;
        assert!(up_next(&film, TODAY).is_some());
    }

    #[test]
    fn progress_ignores_specials_and_unreleased() {
        let mut series = title(&["s0e1", "s1e1", "s1e2"], seen(&["s1e1"], 1));
        assert_eq!(progress(&series, TODAY), Progress::InProgress);
        series.info.videos[2].released = Some("2999-01-01".into());
        assert_eq!(progress(&series, TODAY), Progress::Watched);
        series.watch.clear();
        assert_eq!(progress(&series, TODAY), Progress::New);
    }

    #[test]
    fn progress_of_a_film() {
        let film = |watch| progress(&title(&[], watch), TODAY);
        assert_eq!(film(vec![]), Progress::New);
        assert_eq!(film(seen(&["x"], 1)), Progress::Watched);
        assert_eq!(
            film(vec![state("x", MINUTE, true, 1)]),
            Progress::InProgress
        );
    }

    #[test]
    fn unknown_episodes_still_resume() {
        let next = up_next(&title(&[], vec![state("s1e4", MINUTE, false, 1)]), TODAY).unwrap();
        assert_eq!(next.video_id, "s1e4");
    }
}
