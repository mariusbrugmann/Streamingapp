<p align="center">
  <img src="assets/icon.svg" alt="" width="96">
</p>

<h1 align="center">Streamingapp</h1>

<p align="center">
  A free media player for Windows. It starts empty, and you fill it.<br>
  You add the addons. It finds the best source for a film, and plays it.
</p>

<p align="center">
  <a href="https://github.com/mariusbrugmann/Streamingapp/releases/latest"><b>Download for Windows</b></a>
  &nbsp;&nbsp;&nbsp;
  <a href="https://mariusbrugmann.github.io/Streamingapp/">Website, where you can try it</a>
  &nbsp;&nbsp;&nbsp;
  <a href="docs/development.md">For developers</a>
</p>

![A short film: the empty app gets an addon and fills with film posters. A film plays, its source fails, and the next one goes on. The films are invented](docs/images/film.gif)

## What it is, and what it isn't

| It is | It isn't |
| --- | --- |
| **A player for Windows 10 and 11**, for films and series | **A streaming service.** It has no films, and nobody sells you any |
| **One place for your addons.** It works with addons made for the open [Stremio addon protocol](https://github.com/Stremio/stremio-addon-sdk/blob/master/docs/protocol.md) | **A place to find addons.** It comes with none and suggests none. You choose them, and what you use them for is up to you |
| **A memory.** It keeps your library and knows where you stopped | **From Stremio.** It is a separate project, not affiliated with them |
| **Free software.** Everyone can read, check and change its code | **For phones, TVs, Mac or Linux** |

## What it does

- **Play starts a good source.** The app tests links when you open a title, so it knows which ones work and start fast.
- **When a source fails, the film goes on.** The next source takes over where you were.
- **Search answers while you type**, also without internet, from the lists of your addons.
- **It goes on where you stopped**, and with the next episode.
- **Subtitles** come from the video, from addons, or from your own files.
- **Filters** hide sources you do not want, and **profiles** each have their own addons.
- **It takes your Windows colour**, in light and in dark. The logo does too.
- **Torrents stay off** until you accept what they do. They can go through a SOCKS5 proxy.

![The start page in the colour of Windows, with the film watched last on top. The films are invented](docs/images/home.png)

## Install

1. Get the file that ends in `-setup.exe` from the [newest version](https://github.com/mariusbrugmann/Streamingapp/releases/latest). You need a 64-bit Windows 10 or 11.
2. Run it. It needs no administrator.
3. Under **Addons**, paste the link of an addon that you trust.

**Windows may warn about an unknown publisher.** Choose **More info**, then **Run anyway**. Windows warns about programs without a certificate from a company it knows. Those cost money every year, and this project has none.

<details>
<summary>Check that you have the file that was published</summary>

Compare its SHA-256 with `SHA256SUMS` on the download page:

```powershell
Get-FileHash (Get-Item *-setup.exe)
```

</details>

The app looks for a new version once a day. It installs one only when you say so and its signature is right. You can turn that off in **Settings**.

## Privacy

No account, no statistics, no crash reports: the makers of the app learn nothing. But your addons learn what you open and search for, and whoever the app connects to sees your IP address. [Privacy](docs/privacy.md) names everyone who learns something, and what.

## Problems and ideas

[Open an issue](https://github.com/mariusbrugmann/Streamingapp/issues/new/choose). **Never post an addon link with your settings in it, or a stream link**, also not in a screenshot. Others could use your accounts with them. Report security faults [privately](SECURITY.md).

Want to change something yourself? Begin with [For developers](docs/development.md) and [Contributing](CONTRIBUTING.md).

## Licence

[GPL-3.0-or-later](LICENSE). The licences of everything inside are in the app, under **Settings**.
