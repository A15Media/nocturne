# NOCTURNE

**A boring calculator that hides an encrypted media vault.**

It looks and works exactly like the Windows calculator. Type your secret code and press `=`, and the calculator blows apart and the vault opens: search the web, pull videos, and keep everything encrypted on disk.

<p align="center">
  <img src="docs/calculator.png" width="210" alt="The calculator">
  &nbsp;
  <img src="docs/reveal.png" width="520" alt="The reveal">
</p>

<p align="center"><img src="docs/home.png" width="760" alt="The vault"></p>

---

## Install (one line)

Open **PowerShell** (Start → type `powershell` → Enter) and paste:

```powershell
irm https://raw.githubusercontent.com/A15Media/nocturne/main/install.ps1 | iex
```

That's it. It installs only what's missing (ffmpeg, Python, yt-dlp, curl_cffi) plus the app, for your user only. No admin needed. Run the same line again any time to update.

> Windows 10 or 11, 64-bit. Takes 2–5 minutes the first time.

### Or install by hand

1. Download `Calculator_x.y.z_x64-setup.exe` from [Releases](../../releases) and run it.
   Windows may warn that the app is unrecognized (it isn't code-signed): click **More info → Run anyway**.
2. Install the helpers it uses:
   ```powershell
   winget install Gyan.FFmpeg
   winget install Python.Python.3.12
   pip install -U yt-dlp curl_cffi
   ```

---

## First run

1. Open **Calculator** from the Start menu.
2. Type a code of **12 or more keys**, e.g. `4821*93+7705`, then **hold `=`** for a second.
3. Type the same code again and **hold `=`** again. The reveal plays.
4. **Write down the 40-digit recovery key** it shows. It is shown once. It opens the vault on any PC if you forget the code.

After that: type your code and tap `=`. A wrong code just shows the math answer.

| Key | What it does |
|---|---|
| `Esc` | Lock instantly |
| `Ctrl` + `Alt` + `Space` | Lock and hide from anywhere |
| `Ctrl` + `K` | Command palette |
| `/` | Search the library |
| `Ctrl` + `V` | Paste a link to pull it |

---

## What it does

- **Search** YouTube, SoundCloud, NicoNico and 30+ other sites, plus adult sites (PornHub, RedGifs, XVideos, XHamster, XNXX, Eporner, YouPorn; can be hidden in Settings)
- **Preview** anything before saving it, with a quality picker
- **Pull** any link, playlist or channel; **subscriptions** fetch new uploads automatically
- **Library** with favorites, ratings, tags, collections, history, continue-watching and hover-scrub previews
- **Player** with speed, picture-in-picture, A–B loop, screenshots, resume and full keyboard control
- **Tools** to cut clips, convert to MP4 and extract MP3
- **Tor / proxy** routing, cookie import, stats

<p align="center"><img src="docs/player.png" width="760" alt="The player"></p>

## Security

- **Encryption:** AES-256-GCM with a separate key per file. Downloads are encrypted as they stream in and never touch the disk in the clear.
- **Your code:** run through Argon2id (256 MiB, tuned to ~1 second per guess) and **bound to your Windows account** (DPAPI) by default.
- **Recovery key:** 40 digits, typed on the calculator.
- **Optional USB keyfile:** require a file as well as the code.
- **Decoy code:** opens a separate, harmless vault.
- **Duress code:** silently destroys the real vault, then opens the decoy.
- **Nothing to read on disk:** no file names, no thumbnails, padded sizes, a fixed-size key file, and storage disguised as a browser cache.
- **Auto-lock** on minimize, Win+L, sleep or idle.
- **Invisible to capture:** screenshots and screen-sharing show nothing.

<p align="center"><img src="docs/security.png" width="760" alt="Security settings"></p>

**Limits.** Turn on BitLocker / Device Encryption: it is the only thing that protects RAM swapped to disk and originals deleted from an SSD. While the vault is unlocked, anything running as your Windows user can see what you see. And anyone who has read this page knows a "Calculator" can be a vault, which is what the decoy and duress codes are for.

Forgot the code and lost the recovery key? The data is gone. To start over: close the app and delete `%APPDATA%\com.basic.calculator`.

---

## Build from source

Needs [Rust](https://rustup.rs), [Node.js](https://nodejs.org), and the Visual Studio C++ build tools.

```powershell
git clone https://github.com/A15Media/nocturne
cd nocturne
npm install
npm run build      # → src-tauri/target/release/bundle/nsis/*-setup.exe
npm run dev        # run with live reload
```

Code layout: `ui/` is the front end (plain HTML/CSS/JS, no build step). `src-tauri/src/` is the Rust backend: `crypto.rs` (file format), `store.rs` (key slots, decoy, duress), `jobs.rs` (download pipeline), `search.rs` (scrapers), `media.rs` (decrypting playback). Run `cargo test --release` in `src-tauri` for the crypto and key-slot tests.

## Credits & license

MIT, see [LICENSE](LICENSE). The successor to [Stream Mirror X](https://github.com/A15Media/stream-mirror-x), rebuilt in Rust. Bundles [hls.js](https://github.com/video-dev/hls.js); see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Only download content you have the right to. Adult sources are for adults only.
