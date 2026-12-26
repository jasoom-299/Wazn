<div dir="rtl">

# وزن

مكسر صوت لويندوز، ومعه استوديو للمايك وتسييف للّقطات. مجاني، والواجهة عربي وإنجليزي.

**[نزّل آخر نسخة](../../releases)** ثم افتح `WaznSetup.exe`.

> **نسخة تجريبية (beta).** اختُبرت في محاكي ويندوز، وللحين ما اختُبرت كفاية على أجهزة حقيقية. إذا شي ما اشتغل معك، افتح [Issue](../../issues) واكتب نوع الجهاز وكرت الشاشة، وأرفق `log.txt` (الإعدادات ← «ملف المشاكل»).

![المكسر](docs/mixer.png)

## وش يسوي

- **المكسر:** قنوات للعبة والشات والميديا وقناة ثانوية. تسحب البرامج بينها، ولكل برنامج صوته.
- **السماعة:** تبدّلها من المكسر على طول، وتقدر تطلّع كل قناة على جهاز بروحها.
- **ربعي يسمعون:** تختار أي قناة توصل لربعك مع صوتك، بفيدر ثاني ما يغيّر الصوت عندك. وصوتها ينزل عندهم وأنت تتكلم.
- **المايك:** عزل صوت بالذكاء الاصطناعي بمستويين، وتقليل ضجيج الخلفية والضربات، وبوابة ضجيج، وكمبريسر، وإيكولايزر، ووزنيات جاهزة وتحفظ وزنياتك. وتقدر تجرّب مايكك: تسجّل وتسمع نفسك قبل وبعد، ويضبط لك قوته.
- **الأصوات:** لوحة أصوات توصل لربعك من المايك، ولكل صوت اختصار.
- **إشعار فوق اللعبة:** يبيّن لك إن المايك انكتم أو اللقطة انحفظت بدون ما تطلع من اللعبة.
- **اللقطات:** يحتفظ بآخر الوقت في الذاكرة ويسيّفه لما تضغط `Alt+F8`. تختار المدة والجودة والفريمات والمكان.
- **مؤثرات القنوات:** إيكولايزر وصوت ذكي وصوت محيطي، ووزنيات جاهزة لأشهر الألعاب.
- **التحديث:** لما تفتح البرنامج وفيه نسخة أجدد، يطلب منك تحدّث، وبضغطة وحدة ينزّلها ويثبّتها.

![ضبط المايك](docs/microphone.png)

## تحتاج

- ويندوز 10 (نسخة 2004 أو أحدث) أو ويندوز 11، بنسخة 64 بت.
- [VB-CABLE](https://vb-audio.com/Cable/) المجاني، عشان يوصل صوتك المعدّل للدسكورد والألعاب. المكسر واللقطات يشتغلون بدونه.
- لمؤثرات القنوات بس: مخرج صوت ما تستخدمه، مثل Steam Streaming Speakers.

البرنامج مب موقّع رقميًا، فويندوز بيطلع تحذير أول مرة. بصمة SHA-256 لكل نسخة مكتوبة في صفحة التنزيل عشان تتأكد إن الملف ما تغيّر.

## في الدسكورد

من Voice & Video خل Input Device على `CABLE Output`، وطفّ Noise Suppression وEcho Cancellation وAutomatic Gain Control. إذا خليت عزل الدسكورد شغّال بيمسح صوت اللعبة عن ربعك.

## الخصوصية

المعالجة كلها على جهازك. البرنامج ما يرسل صوتك ولا لقطاتك لأي مكان، وما يحتاج حساب. الاتصال الوحيد بالإنترنت إنه يشوف صفحة التنزيل هني في GitHub إذا فيه نسخة أجدد.

</div>

---

# Wazn (English)

A sound mixer for Windows with a microphone studio and a clip saver. Free, in Arabic and English.

**[Download the latest version](../../releases)** and open `WaznSetup.exe`.

> **Beta.** Tested in a Windows emulator, not yet enough on real computers. If something fails, please open an [issue](../../issues) with your Windows version and graphics card, and attach `log.txt` (Settings, "Problem log").

- **Mixer:** game, chat, media and other. Drag programs between channels; each program also has its own volume.
- **Headphones:** switch them right from the mixer, or send a channel to its own device.
- **Friends hear:** choose which channels reach your friends along with your voice, on a second fader that never changes what you hear. It can drop while you talk.
- **Microphone:** two levels of AI voice isolation, background and impact noise reduction, noise gate, compressor, equaliser and presets. A trial records you and plays it back before and after, and can set your level.
- **Sounds:** a sound board that friends hear through your microphone, with a shortcut for each sound.
- **Note over the game:** shows that you are muted or that a clip was saved, without leaving the game.
- **Clips:** keeps the last moments in memory and saves them with `Alt+F8`.
- **Channel effects:** equaliser, smart volume, spatial sound, and presets for popular games.
- **Updates:** when a newer version is out, Wazn asks for it as you open it and installs it with one click.

**You need** 64-bit Windows 10 (version 2004 or later) or Windows 11, and the free [VB-CABLE](https://vb-audio.com/Cable/) for friends to hear your processed voice. Channel effects also need a sound output you do not use, such as Steam Streaming Speakers.

The program is not code-signed, so Windows shows a warning the first time. All processing happens on your computer: your voice and clips are never sent anywhere and no account is needed. The only connection Wazn makes is to look at this project's release page on GitHub for a newer version.

## Building

| Folder | What it holds |
| --- | --- |
| `dsp/` | sound processing, no Windows code |
| `app/` | the program: WASAPI, routing, shortcuts, clips, tray, window |
| `ui/src/` | the interface; `python3 ui/src/build.py` writes `ui/index.html` |
| `tools/presets.py` | the source of the built-in presets; it writes `app/src/presets.json` |
| `installer/` | the NSIS script and third-party licences |
| `tools/build-ffmpeg.sh` | the exact build of `wazn-clip.exe` |

Use Rust with the `x86_64-pc-windows-gnu` target and MinGW-w64: `cargo build --release -p wazn --target x86_64-pc-windows-gnu`, then put `WebView2Loader.dll` and `wazn-clip.exe` next to `Wazn.exe`.

The tests (`cargo test --release -p wazn-dsp`) need `clean_freesound_33711.wav` and `noisy_snr0.wav` from the `assets` folder of [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet), placed in `vendor/DeepFilterNet/assets/`.

## Releasing

Raise the version in `app/Cargo.toml`, `app/app.rc`, `app/app.manifest` and `installer/wazn.nsi`, build, and publish a GitHub release whose tag is the version (`v1.2.0`) with the installer attached as `WaznSetup.exe`. Every copy from 1.1.0 on finds it by itself and checks its SHA-256 before running it.

## Credits

Built on DeepFilterNet, RNNoise, FFmpeg, x264, wry, tao and others. See [THIRD-PARTY.txt](installer/licenses/THIRD-PARTY.txt). Wazn is an independent project, not affiliated with any headset, mixer or game maker. Game names only say what a preset is meant for; the tuning is Wazn's own.
