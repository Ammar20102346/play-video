# play-video

<a href="#arabic"><kbd>العربية</kbd></a>

<a id="english"></a>

# English

## What is play-video?

`play-video` is a simple command-line screen recorder for **Arch Linux with Hyprland (Wayland)**. Despite its name, it **records** video; it does not play video.

It can record:

- A region you drag with the pointer.
- A full monitor, with mouse selection when multiple monitors are available.
- A window you click on.

Audio options:

- No audio (video only).
- System audio only.
- Microphone only.
- System audio and microphone mixed together into one audio track.

The result is saved as **MP4 (H.264 + AAC)** in:

```text
~/Videos/play-video/
```

## Download and install

### 1) Clone the project

```bash
git clone https://github.com/Ammar20102346/play-video.git
cd play-video
```

### 2) Install the requirements on Arch Linux

```bash
sudo pacman -S --needed \
  hyprland wf-recorder slurp ffmpeg libpulse \
  pipewire pipewire-pulse wireplumber rust
```

> Run `play-video` from a terminal inside a native Hyprland session. It does not use X11 or XWayland.

### 3) Build and install

```bash
cargo build --release --locked
install -Dm755 target/release/play-video "$HOME/.local/bin/play-video"
```

Or install directly with Cargo:

```bash
cargo install --path . --locked
```

If you get `play-video: command not found`, add the install directory to `PATH`:

```bash
# bash or zsh: add this line to ~/.bashrc or ~/.zshrc
export PATH="$HOME/.local/bin:$PATH"
```

Then verify the installation:

```bash
play-video --version
```

## Usage

From a terminal inside Hyprland, run:

```bash
play-video
```

You will see:

```text
Select capture mode:
  1) Region
  2) Full screen
  3) Window
```

- **1) Region:** drag a rectangle with the pointer. Press `Esc` to cancel.
- **2) Full screen:** a single monitor is selected automatically. With multiple monitors, click the monitor you want. Press `Esc` to cancel.
- **3) Window:** click the window you want to record. Press `Esc` to cancel.

Then answer the two audio questions:

```text
Record system audio? [Y/n]
Record microphone audio? [y/N]
```

- `[Y/n]`: default **Yes**; press Enter to enable system audio.
- `[y/N]`: default **No**; press Enter to disable the microphone.
- `y`, `yes`, `n` and `no` are accepted case-insensitively.

Recording starts with:

```text
Recording... Press Ctrl+C to stop and save.
```

Press **Ctrl+C** to stop and save. The saved path is printed:

```text
Recording saved successfully: /home/username/Videos/play-video/2026-12-30_14-30-00.mp4
```

If the filename already exists, a numeric suffix such as `_1` or `_2` is added instead of overwriting it.

## Quick notes

- **Recording defaults:** H.264 at CRF 20, 30 fps, with AAC audio when enabled.
- **Audio mixing:** when both system and microphone audio are enabled, a temporary PipeWire mix is created and removed automatically afterward.
- **No persistent changes:** default audio devices are never changed.
- **One monitor per region:** a selected region must stay inside one monitor.
- **Windows:** the window rectangle is captured as it was at selection time; it does not follow the window if moved or resized.
- **Cancel:** pressing `Esc` before recording starts exits without creating any file.
- **Cleanup:** on Ctrl+C or SIGTERM the recorder is stopped safely, temporary processes are cleaned up, and the final file is published only if it is valid and non-empty.
- **Performance:** encoding is software-based (no GPU); 1440p or 4K recording can use significant CPU.

## Quick troubleshooting

**PipeWire is not running:**

```bash
systemctl --user status pipewire pipewire-pulse wireplumber
systemctl --user start pipewire pipewire-pulse wireplumber
pactl info
```

**Check or change default devices:**

```bash
pactl get-default-sink
pactl get-default-source
wpctl status
pavucontrol
```

**Check required tools:**

```bash
command -v wf-recorder slurp hyprctl pactl
hyprctl monitors
```

**Check that you are inside Hyprland/Wayland:**

```bash
echo "$XDG_SESSION_TYPE $WAYLAND_DISPLAY $HYPRLAND_INSTANCE_SIGNATURE"
```

If a tool is missing, the program prints its name and the `pacman` command needed to install it.

## Full documentation

For complete details — architecture, all options, detailed troubleshooting, limitations, verification results and a manual test checklist — see:

- [`docs/REFERENCE.md`](docs/REFERENCE.md)

## Uninstall

```bash
rm -f "$HOME/.local/bin/play-video"
# Optional: remove recordings
rm -rf "$HOME/Videos/play-video"
```

## License

MIT — see [LICENSE](LICENSE).

---

<a id="arabic"></a>

# العربية

<a href="#english"><kbd>English</kbd></a>

## ما هو؟

`play-video` أداة بسيطة من سطر الأوامر لتصوير الشاشة على **Arch Linux مع Hyprland (Wayland)**. رغم الاسم، الأداة **تسجّل الفيديو ولا تشغّله**.

تستطيع تسجيل:

- منطقة تحددها بالمؤشر.
- شاشة كاملة، مع اختيار الشاشة عند وجود أكثر من شاشة.
- نافذة تحددها بالنقر عليها.

مع خيارات الصوت:

- بدون صوت (فيديو فقط).
- صوت النظام فقط.
- الميكروفون فقط.
- صوت النظام والميكروفون معًا في مسار صوتي واحد مدمج.

ويُحفظ الناتج بصيغة **MP4 (H.264 + AAC)** داخل:

```text
~/Videos/play-video/
```

## التنزيل والتثبيت

### 1) نزّل المشروع

```bash
git clone https://github.com/Ammar20102346/play-video.git
cd play-video
```

### 2) ثبّت المتطلبات على Arch Linux

```bash
sudo pacman -S --needed \
  hyprland wf-recorder slurp ffmpeg libpulse \
  pipewire pipewire-pulse wireplumber rust
```

> يجب تشغيل `play-video` من طرفية داخل جلسة Hyprland الأصلية. لا يستخدم البرنامج X11 أو XWayland.

### 3) ابنِ المشروع وثبّته

```bash
cargo build --release --locked
install -Dm755 target/release/play-video "$HOME/.local/bin/play-video"
```

أو بدلًا من ذلك، ثبّته عبر Cargo مباشرة:

```bash
cargo install --path . --locked
```

إذا ظهرت رسالة `play-video: command not found`، أضف مجلد التثبيت إلى `PATH`:

```bash
# bash أو zsh: أضف السطر إلى ~/.bashrc أو ~/.zshrc
export PATH="$HOME/.local/bin:$PATH"
```

وبعدها تأكد من التثبيت:

```bash
play-video --version
```

## طريقة الاستخدام

من طرفية داخل Hyprland شغّل:

```bash
play-video
```

ستظهر القائمة:

```text
Select capture mode:
  1) Region
  2) Full screen
  3) Window
```

- **1) Region:** اسحب بالمؤشر لتحديد المنطقة. اضغط `Esc` للإلغاء.
- **2) Full screen:** إذا كانت لديك شاشة واحدة فسيتم اختيارها تلقائيًا. مع وجود عدة شاشات، انقر على الشاشة المطلوبة. اضغط `Esc` للإلغاء.
- **3) Window:** انقر على النافذة التي تريد تسجيلها. اضغط `Esc` للإلغاء.

بعد ذلك سيطرح البرنامج سؤالين للصوت:

```text
Record system audio? [Y/n]
Record microphone audio? [y/N]
```

- `[Y/n]`: الافتراضي **نعم**؛ اضغط Enter لتفعيل صوت النظام.
- `[y/N]`: الافتراضي **لا**؛ اضغط Enter لتعطيل الميكروفون.
- تُقبل الإجابات `y` و`yes` و`n` و`no` بأي حالة أحرف.

عند بدء التسجيل ستظهر:

```text
Recording... Press Ctrl+C to stop and save.
```

اضغط **Ctrl+C** لإيقاف التسجيل وحفظه، وسيظهر مسار الملف:

```text
Recording saved successfully: /home/username/Videos/play-video/2026-12-30_14-30-00.mp4
```

إذا كان اسم الملف موجودًا مسبقًا، يضيف البرنامج لاحقة رقمية مثل `_1` أو `_2` بدل الكتابة فوقه.

## ملاحظات سريعة

- **إعدادات التسجيل:** H.264 بجودة CRF 20، بمعدل 30 إطارًا في الثانية، وصوت AAC عند الحاجة.
- **دمج الصوت:** عند تفعيل صوت النظام والميكروفون معًا، يُنشئ البرنامج مسار خلط مؤقتًا في PipeWire ثم يحذفه تلقائيًا بعد الانتهاء.
- **بدون تغييرات دائمة:** لا يغيّر البرنامج أجهزة الصوت الافتراضية لديك.
- **منطقة واحدة:** يجب أن تكون المنطقة المحددة داخل شاشة واحدة.
- **النوافذ:** يتم تسجيل مستطيل النافذة كما هو وقت الاختيار؛ لن يتابعها إذا تحركت أو تغيّر حجمها.
- **الإلغاء:** الضغط على `Esc` قبل بدء التسجيل يخرج دون إنشاء أي ملف.
- **التنظيف:** عند Ctrl+C أو SIGTERM يُنهي البرنامج التسجيل بشكل آمن، ينظّف العمليات المؤقتة، ثم ينشر الملف النهائي فقط إذا كان صالحًا وغير فارغ.
- **الأداء:** الترميز برمجي (بدون GPU)، لذلك قد يستهلك التسجيل بدقة 1440p أو 4K موارد CPU كبيرة.

## استكشاف الأخطاء بسرعة

**PipeWire لا يعمل:**

```bash
systemctl --user status pipewire pipewire-pulse wireplumber
systemctl --user start pipewire pipewire-pulse wireplumber
pactl info
```

**معرفة الأجهزة الافتراضية أو تغييرها:**

```bash
pactl get-default-sink
pactl get-default-source
wpctl status
pavucontrol
```

**التأكد من وجود أدوات التصوير:**

```bash
command -v wf-recorder slurp hyprctl pactl
hyprctl monitors
```

**التأكد من أنك داخل Hyprland/Wayland:**

```bash
echo "$XDG_SESSION_TYPE $WAYLAND_DISPLAY $HYPRLAND_INSTANCE_SIGNATURE"
```

إذا كانت هناك أداة ناقصة، سيعرض البرنامج اسمها وأمر `pacman` اللازم لتثبيتها.

## التوثيق الكامل

للتفاصيل الكاملة بالإنجليزية — البنية الداخلية، جميع الخيارات، استكشاف الأخطاء المفصّل، القيود، نتائج الاختبارات، وقائمة اختبار يدوية — راجع:

- [`docs/REFERENCE.md`](docs/REFERENCE.md)

## إلغاء التثبيت

```bash
rm -f "$HOME/.local/bin/play-video"
# اختياري: حذف التسجيلات
rm -rf "$HOME/Videos/play-video"
```

## الرخصة

MIT — راجع [LICENSE](LICENSE).
