# App checklist

Run the installer, the file that ends in `-setup.exe`. Windows may warn about an unknown publisher; choose **More info**, then **Run anyway**. It needs no administrator, and the app is then in the Start menu. To remove it, use **Installed apps** in the Windows settings.

The app starts empty. Use your own addons, for things you have the right to watch. Installed addons are kept in `%APPDATA%\io.github.mariusbrugmann.streamingapp`; deleting that folder resets the app.

Mark each item pass or fail, with a note if something looked wrong or was hard to understand.

New in version 0.2.1: 47. New in version 0.2.0: 45 and 46. New in version 0.1.1. If you went through this list with version 0.1.0, these are enough:

- [ ] 41. Version 0.1.0 offers version 0.1.1 under **Settings**, **Updates**. **Restart and install** starts the new version, with your addons, library and positions in place.
- [ ] 42. Play an episode until its credits. A card offers the next one and counts down from 10. **Play now** starts it at once, and **Watch credits** lets this one run to its end. Pausing stops the countdown.
- [ ] 43. Open a film with many sources and wait half a minute. Without a click, up to 12 links and, with torrents on, up to 6 torrents say **Fast**, **Slow** or why they do not work. **Play** takes a good one.
- [ ] 44. Go through **Library** and your lists. Titles show their pictures. Turn off your internet connection, open a list, and turn it on again: missing pictures appear by themselves.

The whole list:

- [ ] 1. Install one of your addons by pasting its link. The app shows what it offers before you confirm.
- [ ] 2. Home and Discover show its lists, and scrolling loads more.
- [ ] 3. Search finds a film you know.
- [ ] 4. The film's page lists sources while they arrive. Nothing moves under the pointer.
- [ ] 5. **Play** starts a good source. Note roughly how long the picture takes.
- [ ] 6. Pause, seek, volume and speed work.
- [ ] 7. **Quality** switches between the resolutions on offer and keeps your place.
- [ ] 8. Audio and subtitle tracks can be changed, if the video has several.
- [ ] 9. Another source can be picked from **Sources** during playback.
- [ ] 10. An episode plays, and the next one starts by itself, during the credits or at the end, as set under **Settings**, **Playback**.
- [ ] 11. Fullscreen works on each monitor you have.
- [ ] 12. Closing the window mid-video stops the sound and the app within 2 seconds.
- [ ] 13. After a restart, your addons and the volume are still there.
- [ ] 14. Stop a film after a few minutes, close the app and start it again. **Resume** on Home goes on from the same place, and an episode you finished says **Watched**.
- [ ] 15. Add a title to your library and find it under **Library**, also after a restart.
- [ ] 16. If one of your addons offers subtitles, choose a language. The next episode uses it by itself.
- [ ] 17. Open a subtitle file from your PC, and shift it with **Earlier** and **Later** (or the keys Z and X) until it fits.
- [ ] 18. Set a limit under **Filters** on a film's page, or in **Settings**. The list follows at once, and the filter is still there after a restart.
- [ ] 19. Turn off your internet connection. The app says what is wrong, and works again once you are back online.

For torrents, use an addon of your own that offers one whose licence allows sharing it, such as an openly licensed film.

- [ ] 20. Pick the torrent, or press **Play** when there is nothing else. The app explains what torrents do and asks before anything is downloaded.
- [ ] 21. Choose **Use torrents**. It plays, and goes on after a jump to a later part. Note roughly how long both take.
- [ ] 22. Note whether Windows asks about the firewall. If it does, choose **Cancel**: the torrent should play anyway.
- [ ] 23. **Sources** shows how many peers there are, and the download and upload speed.
- [ ] 24. Go back to the film's page. In Task Manager, the app's network use drops to about nothing.
- [ ] 25. In **Settings**, turn torrents off. They are hidden, also after a restart.

Settings and profiles:

- [ ] 26. In **Settings**, choose a usual quality and put your languages in order. The next film starts that way, also after a restart.
- [ ] 27. Under **Addons**, **Profiles**, make a second profile with other addons. The menu at the top switches between the two, and Home follows.
- [ ] 28. Export a profile with its links, and import the file under a new name. Its addons work at once. **Then delete the file: whoever has it can use your addons and the accounts in their links.**
- [ ] 29. If a source or trailer is on YouTube, it plays in YouTube's own player inside the app, and **Back** returns to the title.
- [ ] 30. If a source is a web page, the app names the site first and then opens your browser.
- [ ] 31. In **Settings**, let the app open `stremio://` links. **Install** on an addon's page in your browser then opens the app, which asks before it installs anything. After you turn it off, the links no longer open the app.
- [ ] 32. Last of all, **Delete all data** in **Settings**. The app is as empty as on its first start.

Search, tests and updates:

- [ ] 34. Search for a title that you saw deep in one of your addon's lists. It appears under **In your lists** while you type. Turn off your internet connection: it is still found.
- [ ] 35. With torrents turned on, open the page of an openly licensed film that has one, and touch nothing. Within a few seconds the torrent says **Fast**, **Slow** or **No answer yet**, and how many people have it. Note how long **Play** then takes.
- [ ] 36. Play a title that has both a link and a torrent, and turn off your internet connection for a minute. The app says what happens, and once you are back online it goes on from the same place, from the same or another source.
- [ ] 37. If you have a SOCKS5 proxy, set it up under **Settings**, **Torrents**. It says **It works**, and a torrent plays. With a wrong port, torrents do not play at all.
- [ ] 38. Stop a torrent and wait ten seconds. The folder `%LOCALAPPDATA%\io.github.mariusbrugmann.streamingapp\cache\torrents` holds no large files.
- [ ] 39. **Settings**, **Updates** shows the versions of the app, the player and the torrent engine. **Check for updates** says that this is the newest version, or that no release was found while there is none.
- [ ] 40. Once there are two releases: the older one offers the newer, downloads it while a film plays, and installs only after **Restart and install**. Your place in the film is kept.
- [ ] 45. In the settings of Windows, choose another accent colour, and then the other of light and dark, while the app is open. The app follows both at once. Everything stays easy to read, and a playing film always has dark controls.
- [ ] 46. The logo, a play sign with another one behind it, is in the window and on the taskbar, without a background. It takes your accent colour, and changes together with the app. In the Start menu it stays teal.
- [ ] 47. Version 0.2.0 offers version 0.2.1 under **Settings**, **Updates**, and **Restart and install** starts it, with your addons, library and positions in place.

Comparing with Stremio (from the folder `start-compare`, on the same PC and connection):

- [ ] 33. Run `start-compare.exe`; Windows may warn as before. Install the link it shows in this app and in Stremio. Move its window to another screen or minimise it, and make the app as large as it gets. For each of the 30 films, open its page, wait two seconds, and click what starts it: **Play** here, the source in Stremio. Go back once the pink picture shows. Do the same in the second app, and send the file `comparison.txt` that appears next to the program. If Stremio refuses the link, say so instead.

If the picture is broken or black, turn off the graphics card under **Settings**, **Playback**, and say so in your report.

Your library, positions, filters and settings stay on this PC. Addons learn which titles you open, because the app asks them for sources, and those that supply subtitles learn which video starts. More is only sent if you turn it on under **Addons**. [Privacy](../privacy.md) has the details.

## Reporting a fault

Say which number failed, what you expected and what you saw. In the player, **Sources** shows how long each part of the start took. **Export log** under **Settings** saves a file about the last starts; it names addons and sites, but no titles or links.

**Never send an addon link or a stream link, and check screenshots for them.** They can give others access to your accounts.
