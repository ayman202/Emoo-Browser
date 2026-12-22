# متصفح Rust (rustbrowser)

متصفح ويب **مكتوب بالكامل بلغة Rust** بمحرك خاص: لا Chromium، ولا WebKit، ولا WebView.
تحليل HTML5 والـ CSS والتخطيط والرسم والواجهة كلها في هذا المشروع، فوق مكتبات Rust جاهزة للأجزاء الأساسية.

![المتصفح](docs/screenshot-browser.png)

> **حالة المشروع: النسخة 0.3 تجريبية.** هذا محرك حقيقي يعمل، لكنه لا يفتح كل مواقع اليوم بشكل صحيح
> (انظر "ما لا يدعمه بعد" بصراحة أدناه).

## المميزات الحالية

**التنسيق (CSS) والتخطيط** — جُرّب على قوالب حقيقية (Bootstrap 5 وقوالب Start Bootstrap كاملة)
- المحددات: class/id/tag/attribute، `>` `+` `~`، `:not` `:first-child` `:nth-child()` `:nth-of-type()` `:empty` `:checked`…، و**`::before` / `::after`** مع `content` (نص و`attr()`).
- cascade والتخصيص و`!important`، الوراثة، `var(--x)`، `calc()`، الوحدات، `@media`، الألوان (hex/rgb/hsl/أسماء)، **`opacity`** المتدرج.
- **float وclear** (التفاف النص حول العناصر العائمة)، **position**: relative/absolute/fixed مع `top/right/bottom/left` و`z-index` و`transform: translate()`.
- **flexbox** كامل تقريبًا (wrap، grow/shrink مع حدود min-content، auto margins، justify/align، gap)، **grid** (أعمدة `fr`/`repeat`/`auto-fit`)، الجداول (colspan، `border-collapse`، `vertical-align`).
- `display: inline-block` داخل سطر النص، خلفيات الـ inline (`<code>`، الشارات)، `overflow` مع القص، `border-radius`، `box-sizing`، `object-fit`.
- **صور الخلفية** (`background: url() center/cover`) والتدرجات (لون أولي)، و**الصور** PNG/JPEG/GIF/WebP/**SVG** (ملفات وSVG مضمّن) داخل النص.
- **خطوط الويب** `@font-face` (TTF/OTF/WOFF) — فتعمل خطوط الأيقونات مثل Font Awesome.
- **العربية وRTL**: تشكيل الحروف وBiDi عبر `cosmic-text`، `dir="rtl"`، وعكس flex/grid/الجداول.

**النماذج**
- حقول النص/كلمة المرور/textarea/select/checkbox/radio/الأزرار، **الكتابة داخل الحقول** (المؤشر، اللصق، Tab، Enter)، وإرسال النماذج GET وPOST.

**JavaScript** (محرك [Boa](https://github.com/boa-dev/boa) بلغة Rust)
- DOM كامل تقريبًا (`querySelector(All)`، إنشاء/تعديل العناصر، `innerHTML`، `classList`، `style`، `dataset`)، الأحداث (bubbling، `preventDefault`، `onclick`)، المؤقتات، `console`، `location`، `localStorage`، `URL`، Promises.
- **`fetch` و`XMLHttpRequest` و`FormData`** مع سياسة نفس الأصل (SOP) وفحص CORS، و`getBoundingClientRect`/`offsetWidth` من التخطيط الفعلي.

**المتصفح والشبكة**
- تابات، رجوع/تقدم/تحديث، شريط عنوان ذكي (رابط أو بحث DuckDuckGo)، تحميل غير متزامن، HiDPI، شريط تمرير.
- HTTP/1.1 وHTTP/2 (`rustls`)، الكوكيز، gzip/brotli، **ترميزات الصفحات** (windows-1256 وغيرها عبر الترويسة أو `<meta charset>`)، وكيل النظام (proxy)، ملفات CSS/JS/الصور/الخطوط الخارجية و`@import`، `file://`.

## التشغيل

المطلوب: Rust 1.91 أو أحدث (إصدار 2024).

```bash
cargo run --release                       # الصفحة الرئيسية
cargo run --release -- https://example.com
cargo run --release -- ./index.html       # ملف محلي
```

على لينكس لا تحتاج مكتبات تطوير إضافية للبناء؛ وقت التشغيل يحتاج مكتبات X11 أو Wayland المعتادة
(مثل `libxkbcommon`) وخطوطًا مثبتة على النظام (يتم اكتشافها تلقائيًا، ويفضّل خط يدعم العربية).

### اختصارات لوحة المفاتيح

| الاختصار | الوظيفة |
|---|---|
| `Ctrl+T` / `Ctrl+W` | تبويب جديد / إغلاق التبويب |
| `Ctrl+L` / `F6` | التركيز على شريط العنوان |
| `F5` / `Ctrl+R` | تحديث |
| `Alt+←` / `Alt+→` | رجوع / تقدم |
| `Ctrl+Tab` / `Ctrl+1..9` | تبديل التبويبات |
| `Space` / `PageUp` / `PageDown` / `Home` / `End` / الأسهم | التمرير |
| `Ctrl+Click` أو الزر الأوسط على رابط | فتح في تبويب جديد |
| `Ctrl+J` | تشغيل/إيقاف JavaScript (يعيد تحميل الصفحة) |

### لقطة شاشة بدون نافذة (للاختبار)

```bash
cargo run --release -- --screenshot out.png --width 1100 --height 800 ./page.html
# خيارات: --no-js  --wait 600 (مللي ثانية لتشغيل المؤقتات قبل اللقطة)  --scale 2
# ويمكن تعطيل JS دائمًا بمتغير البيئة RUSTBROWSER_NO_JS=1 أو الخيار --no-js
```

## هيكل الكود

| الملف | المسؤولية |
|---|---|
| `src/net.rs` | جلب الصفحات وCSS، تحويل نص شريط العنوان إلى رابط |
| `src/dom.rs` | أدوات فوق شجرة DOM (html5ever) |
| `src/css.rs` | الألوان، الأطوال/`calc`، المحددات، القواعد، `@media` |
| `src/ua.css` | ورقة أنماط المتصفح الافتراضية |
| `src/style.rs` | الـ cascade وحساب النمط لكل عنصر |
| `src/layout.rs` | محرك التخطيط (block/inline/float/position/flex/grid/table/صور/نماذج) |
| `src/forms.rs` | جمع قيم النماذج وبناء طلبات الإرسال |
| `src/js.rs` | ربط محرك Boa بشجرة DOM (دوال Rust الأولية) |
| `src/prelude.js` | واجهة DOM/BOM/الأحداث/المؤقتات مكتوبة بـ JavaScript فوق الدوال الأولية |
| `src/paint.rs` | الرسم البرمجي على مصفوفة بكسلات |
| `src/page.rs` | الصفحة الحيّة: DOM + سكربتات + تخطيط |
| `src/app.rs` | النافذة والتابات والتفاعل (`winit` + `softbuffer`) |

المكتبات: `html5ever` (محلل HTML5)، `cosmic-text` (الخطوط والتشكيل والنص ثنائي الاتجاه)،
`boa_engine` (JavaScript)، `image` + `resvg` (الصور وSVG)، `encoding_rs`، `flate2` (WOFF)، `winit`/`softbuffer` (النافذة)، `reqwest`+`rustls` (الشبكة)، `arboard` (الحافظة).
محلل CSS ومحرك الأنماط والتخطيط والرسم مكتوبة من الصفر.

## ما لا يدعمه بعد (بصراحة)

- **المواقع الثقيلة بـ JavaScript حديث** (React/Vue/Angular، ES modules، Web Components): لن تعمل غالبًا، لأن Boa أبطأ وأقل اكتمالًا من V8،
  والسكربتات تُنفَّذ على خيط الواجهة (توجد حماية ضد الحلقات اللانهائية). `Ctrl+J` يوقف JavaScript للصفحات التي تتجمد.
- **خطوط WOFF2** غير مدعومة (يُستخدم TTF/OTF/WOFF إن وُجدت، وإلا الخط الافتراضي)، ولا `letter-spacing` ولا `text-overflow: ellipsis`.
- **SVG** المضمّن لا يرسم النصوص ولا `<use>` المشير لرموز في مكان آخر من الصفحة.
- لا فيديو/صوت/`<canvas>`/`<iframe>`، ولا `@keyframes`/transitions، ولا `:hover`، ولا `position: sticky` (يُعامل كعادي).
- النماذج: لا `multipart/form-data` (رفع الملفات)، ولا التحقق (validation).
- لا إضافات، ولا مدير تنزيلات، ولا إشارات مرجعية/سجل دائم بعد.
- جُرّب على Linux فقط (X11)؛ Windows وmacOS يُبنيان من نفس الكود عبر CI لكن لم تُختبر يدويًا.

## خارطة الطريق المقترحة

1. WOFF2، و`letter-spacing`، و`text-overflow`، وتحسين `position: sticky`، و`:hover` عبر تتبع المؤشر.
2. ES modules، وتشغيل JavaScript في خيط منفصل، وإعادة تخطيط تدريجية لتحسين الأداء.
3. الإشارات المرجعية والسجل (SQLite)، حظر الإعلانات (`adblock-rust`)، تابات نايمة، مدير تنزيلات.
4. تسريع الرسم بـ GPU (`wgpu`/`vello`) واستبدال الرسم البرمجي.

## الاختبارات

```bash
cargo test
```

## الترخيص

MIT — انظر `LICENSE`.
