# play-video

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
