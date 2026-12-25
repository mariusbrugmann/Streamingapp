# Privacy

The app has no account, no statistics and no crash reports. It sends nothing to its makers.

## What is stored on your PC

In `%APPDATA%\io.github.mariusbrugmann.streamingapp`:

- your addons and profiles. Windows encrypts the addons' links for your Windows account. **Other programs that you run could still read them.**
- your library, how far you watched, and what is marked as watched
- your settings and filters
- for the last starts: the addon, the site, the time, and how long it took

In `%LOCALAPPDATA%\io.github.mariusbrugmann.streamingapp`:

- subtitles, while a video plays
- parts of a torrent while it plays, up to the size you set. They are deleted when you stop. Also addresses of computers in the public torrent network
- files of WebView2, the part of Windows that shows the interface. It runs in private mode, so it keeps no pictures and no history.

Files you export go to your Downloads folder. A profile exported with its links holds those links in readable form.

The app keeps a log only in memory. **Export log** saves it. It names addons and sites, but no titles, links or searches. Nobody gets it unless you send it.

## What others learn

Everyone the app connects to sees your IP address.

- **Addons** are asked for lists, titles and sources, so they learn which titles you open and what you search for. An addon that supplies subtitles is asked when a video starts, and told the file's name, size and fingerprint if the source gives them. Under **Addons** you can also let an addon know what you play and what you change in your library. That is off until you turn it on.
- **Sites with pictures and videos.** The pictures come from wherever the addon says. When you open a title, the app may test the best links before you press **Play**, so those sites can see that. You can turn the tests off in **Settings**.
- **GitHub** is asked once a day whether there is a new version, and at every start while one waits. It sends the new version if you want it. The downloaded installer goes to the folder for temporary files. You can turn that off in **Settings**.
- **YouTube** learns which video you open when its player is shown. It uses the address `youtube-nocookie.com`, and what it stores is gone when the app closes.
- **Other torrent users** see your IP address and which torrent you play, and get parts of it from you while it plays. Trackers and the public torrent network learn the same. This only happens after you accept it.
- **Your browser** opens web pages that an addon offers, and those pages then follow your browser's rules.
- **Microsoft:** the installer downloads WebView2 if your PC has none. WebView2 follows the privacy settings of Windows.

## Deleting everything

**Settings**, **Privacy**, **Delete all data** makes the app as empty as on its first start. Files in your Downloads folder stay.

When you remove the app, tick **Delete the application data** to remove its folders as well.
