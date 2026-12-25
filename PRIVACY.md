# MoonGet browser extension: privacy

The MoonGet extension for Chrome and Edge hands the browser's downloads to MoonGet, a download manager that runs on your
own computer (an add-on of [MoonFiles](https://github.com/zaorenn/moonfiles)). This page says what it reads, where that goes and
what it keeps. The extension's whole source is in [`extension/`](extension/) of this repository.

## In short

- Nothing is sent to us or to anyone else. There is no account, no analytics, no advertising and no code loaded from the internet.
- What the extension reads about a download goes only to the MoonGet program on the same computer, which uses it to download
  that file from the same server your browser would have asked.

## What it reads, and when

Only when the browser starts a download that the extension takes over, or when you choose "Download with MoonGet" in the
right-click menu of a link, a picture, a video or an audio file, it gives the MoonGet program on your computer:

- the download's address, and the address it had reached after redirects;
- the file name the browser suggested, and the file's size when the browser knows it;
- the address of the page the download came from (the referrer);
- the cookies your browser holds for the download's own address, so that a download that needs you to be signed in works as it
  would in the browser (from a private window: that window's own cookies);
- your browser's user-agent text.

To tell a download that answers a submitted form (which it leaves to the browser), the extension notes the addresses of form
submissions for two minutes, in memory only. A small script on every page notices whether Alt is held during a click, so that such
a link stays with the browser; it reads nothing else from pages.

## What it keeps

Three settings, saved with the browser's own extension storage (which your browser may sync to your own account, if you use sync):
whether taking over downloads is on, the size below which files stay with the browser, and the list of sites left to the browser.

The last 20 downloads it decided about, so that its pop-up can show whether a download was taken or which rule left it to the
browser: the file's name, the site's name and what was decided, with the time. This list stays on this computer (it is not synced),
holds no addresses beyond the site's name and no cookies, and an older entry goes when a new one comes.

## What the MoonGet program does with it

It downloads the file from the server the address names, sending the cookies and the referrer only to that server (cookies are
never sent on to another site, also not when a download redirects to one). It keeps the address and the file's progress on your
computer so that a download can be paused and resumed; the cookies of an unfinished download are kept with it, encrypted for your
Windows account. A private window's download is written down nowhere, and an unfinished one is removed when MoonGet ends. It contacts
no server of ours.

## Changes and contact

Changes to this page are in this repository's history. Questions and problems:
[github.com/zaorenn/moonget/issues](https://github.com/zaorenn/moonget/issues).
