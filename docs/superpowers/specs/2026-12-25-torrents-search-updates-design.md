# Torrent tests, built-in search and the update section

Adds to `2026-12-24-media-client-design.md`. Where the two differ, this one counts. Decisions marked **[call]** were made by the builder, and the owner can change them.

## 1. Why

The owner wants to open the app, find any title, and press Play without wondering what will work. Today torrents are never tested before Play, search finds nothing in lists of addons that have no search of their own, and Settings says little about updates.

**Goals**
- Torrents and direct links are tested, ranked and replaced by each other in one system.
- Search finds every title in the lists of the user's addons, at once and without asking anyone.
- Settings shows the state of updates in full.

**Not included**
- A search for torrents, a tracker list of our own, or any suggested addon. The app still finds sources only through addons the user installs.
- Search without any addon. The owner first chose TMDB for it, then decided for the addons' own lists: no key, no service that sees searches, and nothing to agree to. It can be added later.
- Separate updates for mpv or the torrent engine.
- A new look. The interface stays a template.

**It would be a failure if** the app took part in torrents before the user agreed, sent torrent traffic past a proxy that is on, or lost settings in an update.

## 2. Approaches

| Question | Considered | Chosen |
|---|---|---|
| Torrent engine | A separate program; the present `librqbit` inside the app | The present one. It already serves files with `Range` on `127.0.0.1`, supports SOCKS5 and starts at once |
| Search data | TMDB; IMDb's files; the lists of the user's addons | The addons' lists, chosen by the owner: instant, private, no key. A title in no list is found only if an addon can search for it |
| Finding updates | GitHub's REST API with a checksum; the signed `latest.json` of the latest release | The signed file **[call]**. It is already built and tested, a checksum from the same page proves less, and the API adds a request limit and a second thing that can fail |

## 3. Torrents

### Test before Play
- Runs only when torrents are **on**, so after the user accepted the notice, and link tests are on for the app and that addon. The notice and Settings say that opening a title then already shows the user's IP address to others. People who accepted the old notice are asked once more, because it promised less. **[call]**
- After a title was open for 400 ms, the app tests up to two direct links, as now, and up to two torrents, best first (since 0.1.1: [12 and 6](2026-12-26-version-0.1.1-design.md)). Everything else says "Not tested". Each source has a **Test** button. **[call]**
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

- **What is searched:** the titles in every list of the user's addons that needs no choice first, plus lists opened in Discover. Name, year, kind, ID and poster are saved in the app's database, in an FTS5 index. Poster addresses are encrypted, because they can hold an addon's private key.
- **Filling it:** what Home and Discover load is saved at once. In the background the app reads on through each list, up to 10 pages, once a day. It asks one page at a time, waits between them, and stops while a video starts or plays. **[call]**
- **Request:** results appear while typing, from the second letter. Every word must begin a word of the name; accents and capitals do not matter; a year narrows it. The exact name comes first.
- **Addons:** those that can search are asked when typing pauses, and never hold up the saved titles. A title with the same kind and ID appears once, under **In your lists**. The rest stay in groups by addon, as now.
- **Whose titles:** only those of addons that are on in the active profile. Removing an addon deletes its titles. A title not seen in a list for 30 days goes too. At most 50,000 are kept.
- **Title page:** as now, an addon supplies the details. When none has them, a film still opens with what its list said, so sources can be asked for. A series cannot, since nobody knows its episodes; the page says so.
- **Nothing to search:** with no addon that has lists or search, the page says so and offers **Install an addon**. While lists are still being read for the first time, it says that too.
- **Privacy:** searching saved titles tells nobody anything. Search text is not saved, nor is what addons' own search returned.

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
| Search | `inLists`: titles found, and state (empty, reading, ready); groups per addon without repeats |
| Title | `fromList`: whether only a list knew it |
| Updates | `currentVersion`, `latestVersion`, `status`, `downloadPercent`, `lastChecked`, `notes`; commands `checkForUpdate`, `installUpdate`, `openReleasePage` |

No address of a stream or addon and no proxy password reaches the page. The mock has a scenario for every state. `2026-12-24-ui-ux-breakdown.md` gets these screens, states, fields and controls.

## 7. Proof

- **Search:** an addon with lists and no search is installed; a film on the third page of its list is found, opens, and its sources are asked for with the right ID, also after a restart without network. With no addon, the page says what to do.
- **Mixed fallback:** a dead direct link, then a torrent from our own seeder; and a torrent whose seeder disappears in mid-film, then a direct link. Both go on at the same place, on real Windows.
- **Real swarm:** a separate run, started by hand, plays an openly licensed film (Big Buck Bunny, Creative Commons). It does not decide whether other changes pass, because strangers' computers do.
- **Proxy:** with a SOCKS5 proxy of our own, nothing for torrents leaves by another way, including DNS; when it stops, playback ends.
- **Consent:** with "Ask first" or "Off", opening titles causes no torrent traffic at all.
- **Deletion:** the folder is empty after stopping, after a change of source and after leaving a tested title.
- **Updates:** a fake release for every state, and the present test that installs a newer version on real Windows.
- **Speed:** the start targets of the first design still hold, while lists are being read and torrent tests are on.

## 8. Order

1. One scale, fallback both ways and the 15-second limit. 2. Torrent test, deletion and proxy. 3. Search. 4. Updates section. 5. Documents and the full Windows run. Each step leaves a working app.

**Needed from the owner:** the update key and a first release before updates can be tried for real.
