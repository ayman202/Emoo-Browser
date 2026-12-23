# Emoo Browser — Standalone Rust Engine v1.0.0

جميع المواقع في العالم — سواء بُنيت بـ **PHP أو Python أو Node.js أو Java أو C# أو Go أو Rust** — ترسل في النهاية إلى المتصفح أربع تقنيات قياسية فقط: **HTML + CSS + JavaScript + WebAssembly** مع الوسائط والخطوط.

## وحدات المحرك في الإصدار 1.0.0 (25 وحدة Rust)

- **`emoo-downloads`** (جديد): مدير تنزيلات مع إيقاف/استئناف وتطهير أسماء الملفات.
- **`emoo-history`** (جديد): السجل واقتراحات Omnibox واستعادة التبويبات المغلقة مع عزل الوضع الخاص.
- **`emoo-webrtc`** (جديد): صلاحيات الكاميرا/الميكروفون ومنع تسريب IP عبر UDP.
- **`emoo-sandbox`** (جديد): عزل العمليات لكل موقع (Site Isolation) واسترداد التبويبات بعد الأعطال.
- **`emoo-devtools`**: مسجّل طلبات الشبكة ووحدة التحكم وملخص DOM على غرار Chrome DevTools.
- **`emoo-compat`**: موجّه محركات هجين (`EmooNative` / `ServoRust` / `UniversalCompat`) مع Client Hints (`Sec-CH-UA`).
- **`emoo-ext`**: نظام إضافات متوافق مع نموذج **Manifest V3** و`declarativeNetRequest`.

- **`emoo-html`**: محلل HTML5 داخل Arena DOM خالية من Garbage Collector.
- **`emoo-css`** (v0.4.0): محلل CSS مع `var()` وCSS Grid (`repeat()`) والمحددات المتداخلة وألوان `rgb()` والوضع الداكن الشامل.
- **`emoo-layout`** (v0.5.0): محرك Box Model وBlock/Flex/Multi-row CSS Grid مع دعم RTL وLTR.
- **`emoo-gpu`** (v0.6.0): Display List مع `PushClip/PopClip` وDirty-Rect وخطة تشكيل الخطوط العربية RTL (`cosmic-text`) وإعدادات `wgpu`.
- **`emoo-js`** (v0.6.0): مفسر JavaScript يدعم المصفوفات والكائنات وحلقات `for/while` و`try/catch` وطابور **Promise/Microtasks** و`Math` وجسر DOM آمن بميزانية Gas Budget.
- **`emoo-net`** (v0.6.0): تفاوض TLS 1.3 / ALPN (`h3`, `h2`, `http/1.1`) و`Cache-Control/ETag` وحماية SSRF وتلميحات Preconnect وData Saver.
- **`emoo-crypto`** (جديد): فحص Subresource Integrity (`sha256/384/512`) ومقارنة ثابتة الزمن ومنع المحتوى المختلط (Mixed Content).
- **`emoo-forms`** (جديد): التحقق من نماذج HTML5 وترميز `urlencoded` وعزل التعبئة التلقائية لكلمات المرور حسب الأصل وHTTPS.
- **`emoo-workers`** (جديد): مسجّل Web Workers وService Workers مع عزل القنوات وCache API وتجميد التبويبات الخاملة.
- **`emoo-events`**: Hit-Testing لتحديد العنصر عند النقر وتمرير الأحداث (Capturing/Bubbling).
- **`emoo-storage`**: مخزن `localStorage`/`sessionStorage` معزول بحد 5MB لكل أصل وفحص CORS.
- **`emoo-media`**: تعرّف على صيغ الصور من الـ magic bytes وفحص اتجاه النصوص العربية (BiDi RTL).
- **`emoo-wasm`** (v0.4.0): فك ترميز أقسام وتصديرات **WebAssembly** بصيغة LEB128 لتطبيقات Rust/C++/Go/Blazor.
- **`emoo-cookies`**: مخزن جلسات معزول يمنع التتبع عبر المواقع (First-Party Partitioning).
- **`emoo-shield`**: حظر إعلانات v2 بقواعد EasyList وتنظيف معلمات التتبع.
- **`emoo-compat`**: واجهة اختيار المحرك (`EmooNative` السريع، أو **`ServoRust`** المستقل، أو `UniversalCompat` عند الحاجة لـ DRM وWebRTC).
- **`emoo-ext` / `emoo-i18n` / `emoo-pipeline` / `emoo-ui`**.

## الحالة الواقعية والخطوات القادمة

هذا المستودع يمثّل نواة معمارية قابلة للترجمة والاختبار (`cargo test --workspace`)، ولا يعادل بعد توافق محركات مثل Chromium أو Gecko في المواقع الثقيلة (مثل Facebook وNetflix ومكالمات WebRTC). للوصول لتوافق يومي كامل يحتاج المشروع إلى ربط مقابس الشبكة الحقيقية (`quinn`/`hyper`) ومشكّل الخطوط الفعلي (`cosmic-text`) وسطح `wgpu` الحقيقي أو تفعيل وضع `ServoRust`/`UniversalCompat`.

## التشغيل والاختبار

```bash
cargo test --workspace
cargo build --release --bin emoo-ui
```
