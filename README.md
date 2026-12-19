# متصفح Rust (rustbrowser)

متصفح ويب **مكتوب بالكامل بلغة Rust** بمحرك خاص: لا Chromium، ولا WebKit، ولا WebView.
تحليل HTML5 والـ CSS والتخطيط والرسم والواجهة كلها في هذا المشروع، فوق مكتبات Rust جاهزة للأجزاء الأساسية.

![المتصفح](docs/screenshot-browser.png)

> **حالة المشروع: النسخة 0.2 تجريبية.** هذا محرك حقيقي يعمل، لكنه لا يفتح كل مواقع اليوم بشكل صحيح
> (انظر "ما لا يدعمه بعد" بصراحة أدناه).

## المميزات الحالية

**المحرك**
- تحليل HTML5 مطابق للمعيار عبر `html5ever`.
- CSS: محددات (class/id/tag/attribute/`>`/`+`/`~`/descendant/`:not`/`:first-child`...)، الـ cascade والتخصيص و`!important`،
  الوراثة، المتغيرات `var(--x)`، `calc()`، الوحدات (px/em/rem/%/vw/vh/pt)، `@media` (العرض)، ألوان (hex/rgb/hsl/أسماء).
- التخطيط: block flow مع انهيار الهوامش، `box-sizing`، `max-width`/auto margins، inline مع التفاف النص،
  القوائم المرقمة والنقطية، الجداول (colspan)، **flexbox** (الصف، wrap، grow/shrink، justify/align، gap)،
  **grid** (أعمدة `fr`/`repeat`/`auto-fit`)، `border-radius`.
- **العربية واتجاه RTL** من الأساس: تشكيل الحروف وBiDi عبر `cosmic-text`، `dir="rtl"`، عكس flex/grid/الجداول.
- **الصور**: PNG/JPEG/GIF/WebP (مع الشفافية)، `data:` URIs، `width/height`، `border-radius`، الصور الروابط، وتتجمع الصور المتتالية في صف يلتف.
- **JavaScript** عبر محرك [Boa](https://github.com/boa-dev/boa) (Rust خالص): `document` و`window` وعناصر DOM كاملة تقريبًا
  (`querySelector(All)`، `createElement`، `appendChild/insertBefore/remove`، `innerHTML`، `textContent`، `classList`، `style`، `dataset`، السمات)،
  الأحداث (`addEventListener`، `onclick="..."`، bubbling، `preventDefault`، `DOMContentLoaded`/`load`)، المؤقتات
  (`setTimeout/setInterval/requestAnimationFrame`)، `console`، `location`، `localStorage` (في الذاكرة)، `URL`، `Promise`...
  أي تغيير في الـ DOM يُعاد تخطيطه ورسمه تلقائيًا.
- الشبكة: HTTP/HTTPS (`rustls`)، إعادة التوجيه، الكوكيز، gzip/brotli، ملفات CSS/JS/الصور الخارجية و`@import`، `file://`.

**المتصفح**
- تابات، رجوع/تقدم/تحديث، شريط عنوان بإدخال ذكي (رابط أو بحث DuckDuckGo)، مؤشر أمان http/https.
- التنقل غير متزامن (الواجهة لا تتجمد أثناء التحميل)، روابط `#fragment`، شريط تمرير، شريط حالة للرابط.
- دعم الشاشات عالية الدقة (HiDPI).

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
| `src/layout.rs` | محرك التخطيط (block/inline/flex/grid/table/صور) |
| `src/js.rs` | ربط محرك Boa بشجرة DOM (دوال Rust الأولية) |
| `src/prelude.js` | واجهة DOM/BOM/الأحداث/المؤقتات مكتوبة بـ JavaScript فوق الدوال الأولية |
| `src/paint.rs` | الرسم البرمجي على مصفوفة بكسلات |
| `src/page.rs` | الصفحة الحيّة: DOM + سكربتات + تخطيط |
| `src/app.rs` | النافذة والتابات والتفاعل (`winit` + `softbuffer`) |

المكتبات: `html5ever` (محلل HTML5)، `cosmic-text` (الخطوط والتشكيل والنص ثنائي الاتجاه)،
`boa_engine` (JavaScript)، `image` (فك ترميز الصور)، `winit`/`softbuffer` (النافذة)، `reqwest`+`rustls` (الشبكة)، `arboard` (الحافظة).
محلل CSS ومحرك الأنماط والتخطيط والرسم مكتوبة من الصفر.

## ما لا يدعمه بعد (بصراحة)

- **JavaScript جزئي**: لا `fetch`/`XMLHttpRequest` (تُرفض الطلبات)، ولا ES modules (`type="module"`)، ولا Web Components،
  و`getBoundingClientRect`/`offsetWidth` ترجع أصفارًا. الصفحات المبنية بأطر ثقيلة (React/Vue/Angular...) لن تعمل غالبًا.
  السكربتات تُنفَّذ على خيط الواجهة، فسكربت ثقيل قد يجمّد الصفحة لحظات (توجد حماية ضد الحلقات اللانهائية).
- **الصور** المتتالية تُرتَّب كسطر مستقل (لا تختلط داخل سطر النص)، ولا SVG ولا فيديو ولا `<canvas>`، ولا `background-image`.
- **النماذج** `<form>` لا تُرسل (يُرسم شكلها فقط)، ولا إدخال نصوص داخل الصفحة. البحث يتم من شريط العنوان.
- `position` (absolute/fixed/sticky) و`float` غير مدعومة (تُعامل كتدفق عادي)، و`::before/::after` وحالات `:hover` غير مدعومة.
- ترميز الصفحات غير UTF-8 (مثل windows-1256) يحتاج دعمًا إضافيًا.
- لا إضافات، ولا مدير تنزيلات، ولا إشارات مرجعية/سجل دائم بعد.

## خارطة الطريق المقترحة

1. `float` و`position`، وصور inline داخل النص، و`background-image`.
2. النماذج وإدخال النص، و`fetch`/XHR عبر خيط الشبكة، وES modules.
3. تشغيل JavaScript في خيط منفصل، وإعادة تخطيط تدريجية لتحسين الأداء.
4. الإشارات المرجعية والسجل (SQLite)، حظر الإعلانات (`adblock-rust`)، تابات نايمة، مدير تنزيلات.
5. تسريع الرسم بـ GPU (`wgpu`/`vello`) واستبدال الرسم البرمجي.

## الاختبارات

```bash
cargo test
```

## الترخيص

MIT — انظر `LICENSE`.
