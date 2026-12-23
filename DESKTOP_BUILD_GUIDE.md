# دليل بناء Emoo Browser كبرنامج سطح مكتب حقيقي (v1.0.0)

## 1. اختبار جميع الـ 25 وحدة محلياً
```bash
cargo test --workspace
cargo build --release --bin emoo-ui
```

## 2. ما هو جاهز داخل هذا المستودع (25 وحدة Rust)
- درع الخصوصية v2 (`emoo-shield`)، الكوكيز المعزولة (`emoo-cookies`)، والتخزين مع CORS (`emoo-storage`).
- نواة العرض (`emoo-html`، `emoo-css`، `emoo-layout`، `emoo-events`، `emoo-media`، `emoo-gpu`).
- محرك `emoo-js` بمصفوفات وكائنات و`try/catch` وطابور Promises، ومحلل `emoo-wasm` (LEB128).
- الشبكة (`emoo-net`)، الأمان SRI (`emoo-crypto`)، النماذج (`emoo-forms`)، العمال (`emoo-workers`).
- إضافات Manifest V3 (`emoo-ext`)، أدوات المطور (`emoo-devtools`)، التنزيلات (`emoo-downloads`)، السجل الخاص (`emoo-history`)، خصوصية WebRTC (`emoo-webrtc`)، وعزل المواقع (`emoo-sandbox`).

## 3. للوصول إلى توافق Google Chrome / Firefox في جميع المواقع الثقيلة
المتصفحات العالمية (Chrome/Firefox) بُنيت عبر سنوات بعشرات الملايين من السطور البرمجية. للوصول لتشغيل **Facebook وYouTube وNetflix وWebRTC** فعلياً مع الاحتفاظ بسرعة ودرع Emoo:
1. اربط مقابس الشبكة الحقيقية في `emoo-net` مع `quinn` (HTTP/3) و`hyper` (HTTP/2) و`rustls`.
2. اربط `emoo-gpu` مع نافذة `winit` وسطح `wgpu` ومشكّل خطوط `cosmic-text` للعربية RTL.
3. فعّل وضع `ServoRust` (مكتوب بـ Rust بالكامل) داخل `emoo-compat`، وأبقِ وضع `UniversalCompat` اختيارياً للمواقع التي تشترط Widevine DRM أو WebRTC الكامل.
