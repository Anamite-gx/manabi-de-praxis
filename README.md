# Manabi De Praxis

A desktop-style study workspace for Windows: music and video players, focus timer, YT Music and Miorine, an offline assistant.
Version 1.1.5. Developer: Anamite. Free and open source (MIT; see LICENSE for what it does not cover).

## Download
Get the zip from the Releases page, extract it to a drive other than C:, and run `ManabiDePraxis.exe`.
It needs the Microsoft WebView2 Runtime (included in Windows 11).

## Known issue
Spotify is paused: tracks kept skipping inside the app. Sorry. The `web-version` folder holds the initial web browser
release, a few versions old, which is a full build.

## Build
    python tools/prepare.py
    cargo build --release

## Privacy
The app has no analytics or accounts of its own. It serves its page only to your computer. It connects to other services
when you use them: YouTube and YT Music, web searches and links you open. The web version also loads Google Fonts and
Spotify. Those services apply their own privacy policies.
