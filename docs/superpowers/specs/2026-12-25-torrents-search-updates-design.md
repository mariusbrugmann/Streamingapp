# Torrent tests, built-in search and the update section

Adds to `2026-12-24-media-client-design.md`. Where the two differ, this one counts. Decisions marked **[call]** were made by the builder, and the owner can change them.

## 1. Why

The owner wants to open the app, find any title, and press Play without wondering what will work. Today torrents are never tested before Play, search needs an addon, and Settings says little about updates.

**Goals**
- Torrents and direct links are tested, ranked and replaced by each other in one system.
- Search and title pages work with no addon installed.
- Settings shows the state of updates in full.

**Not included**
- A search for torrents, a tracker list of our own, or any suggested addon. The app still finds sources only through addons the user installs.
- Separate updates for mpv or the torrent engine.
- A new look. The interface stays a template.

**It would be a failure if** the app took part in torrents before the user agreed, sent torrent traffic past a proxy that is on, or lost settings in an update.

## 2. Approaches

| Question | Considered | Chosen |
|---|---|---|
| Torrent engine | A separate program; the present `librqbit` inside the app | The present one. It already serves files with `Range` on `127.0.0.1`, supports SOCKS5 and starts at once |
| Search data | TMDB; IMDb's files; TVmaze | TMDB, chosen by the owner: films, series, posters and episodes from one place |
| Finding updates | GitHub's REST API with a checksum; the signed `latest.json` of the latest release | The signed file **[call]**. It is already built and tested, a checksum from the same page proves less, and the API adds a request limit and a second thing that can fail |

## 3. Torrents

### Test before Play
- Runs only when torrents are **on**, so after the user accepted the notice, and link tests are on for the app and that addon. The notice and Settings say that opening a title then already shows the user's IP address to others. People who accepted the old notice are asked once more, because it promised less. **[call]**
- After a title was open for 400 ms, the app tests up to two direct links, as now, and up to two torrents, best first. Everything else says "Not tested". Each source has a **Test** button. **[call]**
- A torrent test finds others who have it, reads the list of files, and fetches the first piece of the chosen file. It ends after 4 s or when the page is left. It reports people found, whether the file list came, and the time to the first piece.
- Play takes over a running or finished test, so the work is not done twice. An unused one is deleted when the page is left, or after 2 minutes.
- Sending to others cannot be ruled out entirely during a test; the upload limit applies.

### One scale

| State | Direct link | Torrent |
|---|---|---|
| Fast | Answered; expected start within 2.5 s | First piece came; expected start within 2.5 s |
| Slow | Answered, but slower | First piece came slower, or fewer than 5 people |
| No answer yet | Nothing within 2 s | No people or no piece within 4 s |
| Dead | Error, refused, or not a video | Not a video, or the file is not in it |
| Not tested, Testing | | |

"No answer yet" is not "Dead" **[call]**: torrents often need longer the first time, and slow links do play. It ranks after everything that may work, and before "Dead". Play may still try both, last.

### Ranking and fallback
- One estimate in milliseconds for both kinds. Order of evidence: test, past starts, labels. The rules for quality, language and main addons stay.
- When a source fails, the next best follows, whichever kind it is, at the same place. A source the user picked is still not replaced without asking.
- **New:** a video that waits for data for 15 s without receiving any counts as lost. The app opens the same source once more, then goes on to the next. Today nothing ends that wait for a torrent.

### Data and proxy
- What a torrent stored is deleted when it stops, also when another source takes its place. Resuming fetches it again. The size setting becomes the most that a playing film may take.
- The address stays random instead of `/stream/{infoHash}/{fileIdx}` **[call]**: a guessable one would tell other programs what is being watched.
- **Proxy for torrents** in Settings: off, or a SOCKS5 host and port with an optional name and password. Windows encrypts the password. Names are looked up by the proxy. While it is on, DHT, UDP trackers, local discovery and incoming connections are off, because they would go past it. If the proxy fails, torrents fail; they never go around it. Settings shows whether it answers. Everything else in the app ignores it.

## 4. Search

- **Module:** `catalogue` in `media-core`, behind a trait, with TMDB as the only implementation. `media-app` merges its results with those of addons.
- **Request:** text goes to TMDB 250 ms after the last key. Films and series are shown; people are not. Then the IMDb IDs of the results are fetched, six at a time. A result can be opened before its ID is there; the page waits for it.
- **Saved titles:** everything TMDB returned goes into an FTS5 index in SQLite, and answers while TMDB is being asked. It is deleted after 150 days, because TMDB allows six months at most, and holds 50,000 titles at most. No list is downloaded beforehand.
- **Addons:** those that can search are asked at the same time, and never hold up the built-in results. A title with the same kind and IMDb ID appears once, under the built-in results. The rest stay in groups by addon, as now.
- **Title page:** an addon's details come first, as now, since its episode numbers match its sources. Without an addon, TMDB supplies the description, picture, running time and episodes, and episodes become `tt…:season:episode`. Seasons are fetched when they are opened. Numbers can differ from an addon's for a few series.
- **No IMDb ID:** the page opens and says that addons cannot be asked for sources.
- **No sources addon:** the page says so and offers **Install an addon**.
- **Offline, refused key, too many requests:** saved titles stay, with a short message and **Try again**. A "too many" answer is respected before asking again.
- **Key:** the owner's free TMDB key goes in when GitHub builds the app, from a repository variable, never into the source. Anyone can extract it from the app, so it protects nothing else. Settings takes a key of one's own, which wins. A build without any key searches saved titles and addons only, and says so.
- **Switch:** built-in search can be turned off. **[call]**
- **Credit:** TMDB's logo and the sentence it requires stand under **About**. TMDB is free only for non-commercial use. If the app ever earns money, this needs an agreement first.
- **Privacy:** TMDB sees the search text and the IP address. The privacy page and the setting say so. The app does not keep searches.

## 5. Updates

- Settings gets an **Updates** section: version of the app, mpv and torrent engine; when it last checked; **Check for updates**; the switch for daily checks.
- States: Idle, Checking, Up to date, Available, Downloading with percent, Ready, Error. Each error says what to do: offline, too many requests, refused signature, disk full, no release published yet.
- **What's new** shows the notes in the app and links to the release on GitHub. Missing notes do not stop an update.
- When the download is done the app says **Restart and install** and waits. It no longer restarts by itself. **[call]** During a film the button stands in Settings and in the bar outside the player.
- The signature, the version inside it and the installer stay as they are. Addons, profiles, library and settings are not touched.
- Nothing can be found before the owner has made the update key and published a release. Until then the section says that this copy cannot update.

## 6. For the interface

| Part | New fields and commands |
|---|---|
| Source | `status` (notTested, testing, fast, slow, noAnswer, dead), `peers`, `firstPieceMs`; command `testSource` |
| Torrents | `engine` (off, starting, running), `proxy` (off, checking, works, fails); settings for the proxy; command `testProxy` |
| Search | group `builtIn` with its own state (saved, loading, ready, offline, refused, noKey, off); groups per addon without repeats |
| Title | `detailsFrom` (addon or TMDB), `noImdbId` |
| Updates | `currentVersion`, `latestVersion`, `status`, `downloadPercent`, `lastChecked`, `notes`; commands `checkForUpdate`, `installUpdate`, `openReleasePage` |

No address of a stream or addon, no proxy password and no TMDB key reaches the page. The mock has a scenario for every state. `2026-12-24-ui-ux-breakdown.md` gets these screens, states, fields and controls.

## 7. Proof

- **Search with no addon:** a new app against a fake TMDB finds a film and a series, opens both, and after a sources addon is installed asks it for the right `tt` IDs. Once, by hand, against the real TMDB.
- **Mixed fallback:** a dead direct link, then a torrent from our own seeder; and a torrent whose seeder disappears in mid-film, then a direct link. Both go on at the same place, on real Windows.
- **Real swarm:** a separate run, started by hand, plays an openly licensed film (Big Buck Bunny, Creative Commons). It does not decide whether other changes pass, because strangers' computers do.
- **Proxy:** with a SOCKS5 proxy of our own, nothing for torrents leaves by another way, including DNS; when it stops, playback ends.
- **Consent:** with "Ask first" or "Off", opening titles causes no torrent traffic at all.
- **Deletion:** the folder is empty after stopping, after a change of source and after leaving a tested title.
- **Updates:** a fake release for every state, and the present test that installs a newer version on real Windows.
- **Speed:** the start targets of the first design still hold, with built-in search and torrent tests on.

## 8. Order

1. One scale, fallback both ways and the 15-second limit. 2. Torrent test, deletion and proxy. 3. Search and title pages. 4. Updates section. 5. Documents and the full Windows run. Each step leaves a working app.

**Needed from the owner:** a TMDB key before step 3 can be tried for real. The update key and a first release before updates can.
