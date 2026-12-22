# ماذا تفعل بعد تحميل ملف ZIP؟

## أسهل طريقة (بدون تنصيب أي أدوات على جهازك — عبر GitHub)
1. فك الضغط عن الملف الذي حمّلته (`emoo-browser-v1.1.0-desktop.zip`).
2. افتح موقع **github.com** وسجّل دخولك (أو أنشئ حساباً مجانياً).
3. اضغط **New repository** وسمّه مثلاً `emoo-browser` ثم اضغط **Create repository**.
4. ارفع الملفات الموجودة **داخل مجلد `emoo-browser/`** (تأكد أن المجلدات `.github` و`desktop` ظاهرة في الصفحة الرئيسية للمستودع).
5. افتح تبويب **Actions** بالأعلى → اختر **Build Emoo Browser Desktop (v1.1.0)** → اضغط **Run workflow**.
6. بعد دقائق، انزل لأسفل صفحة التشغيل عند **Artifacts** وحمّل ملف **`emoo-browser-windows-latest`** (ستجد بداخله ملف التثبيت **`.exe`** أو **`.msi`** لنظام Windows).

## الطريقة الثانية (لو عندك Rust مثبّت على جهازك)
```bash
cargo install tauri-cli --version "^2" --locked
cd desktop && cargo tauri build
```
