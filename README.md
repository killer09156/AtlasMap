# AtlasMap 🗺️

(سابقًا AtlasCraft — formerly AtlasCraft; معرّف المود الداخلي بقى `atlascraft` حتى لا تضيع النقاط المحفوظة، وملف التنزيل صار `atlasmap.smod`)
(formerly AtlasCraft — internal mod id stays `atlascraft` so saved waypoints survive; the download file is `atlasmap.smod`)

مود خريطة مصغّرة (Minimap) لعميل **Starling 0.9.3** (المبني على Sunrise) في Minecraft 26.3 على أندرويد ARM64.
A minimap mod for **Starling 0.9.3** (Sunrise-based), Minecraft 26.3, Android ARM64.

**الإصدار الحالي / Current version: 0.5.3** — الاسم الجديد AtlasMap + وضع سطح/كهف هجين (20 ديسمبر 2026).
New name AtlasMap + hybrid surface/cave mode (20 Dec 2026).

## الميزات / Features

- 🗺️ خريطة مربعة أعلى اليسار، الشمال ثابت فوق (لا تدور مع اللاعب)، تغطية ~128 بلوك
  Square top-left minimap, north-up, ~128-block coverage
- 🎨 ألوان تضاريس حقيقية بألوان خريطة فانيلا مع تظليل حسب الارتفاع، وتحديث تدريجي خفيف على الأداء
  Real terrain colors using vanilla map colors with height shading, incremental low-cost updates
- 📍 إحداثيات X / Y / Z مباشرة تحت الخريطة — Live X/Y/Z coordinates under the map
- 🧭 سهم لاعب برتقالي يدور مع اتجاه نظرك — Orange player arrow rotating with your facing direction
- 📌 نقاط Waypoints تنحفظ حتى بعد إغلاق اللعبة، وتظهر على الخريطة حتى لو بعيدة (تثبت على الطرف باتجاهها)
  Persistent waypoints, drawn on the map and clamped to the edge when far away
- 🏔️ وضع سطح/كهف هجين (v0.5.3): في العالم العادي الخريطة تعرض السطح بشكل عام ثابتًا مهما صعدت أو نزلت، وإذا دخلت كهفًا تتحول تلقائيًا لعرض طبقة الكهف حول مستواك
  Hybrid surface/cave mode: stable overworld surface view, automatically switching to the cave layer around your level underground
- 🌀 علامة بوابة الإند: معيّن بنفسجي مكتوب جنبه **End** يكشف البوابة من مسافة 80 بلوك
  (حتى لو إطارها غير مفعّل، وبوابات القيتواي في الإند)، وينحفظ موقعها لكل بُعد فتبقى
  العلامة تدلّك عليها من بعيد مثبّتة على طرف الخريطة
  End portal marker: purple **End** diamond detecting the portal within 80 blocks
  (including an unactivated frame and End gateways), saved per dimension and
  edge-clamped so it keeps pointing the way when you are far

## المتطلبات / Requirements

- Starling **0.9.3** (Sunrise) — Minecraft **26.3** — جهاز ARM64
- المود أصلي (native) بلغة Rust بصيغة `.smod`، ويُبنى على جهازك عبر Compile

## التثبيت / Install

1. نزّل ملف `atlasmap.smod` من الإصدارات (Releases) أو ابنِه من المصدر (تحت).
2. افتح الملف بتطبيق Starling لاستيراده.
3. داخل اللعبة: **Options > Mods > Compile** وانتظر انتهاء التجميع.
4. اضغط **Restart now** وادخل عالمًا — بتظهر الخريطة أعلى اليسار.
5. بعد كل تحديث لـStarling أعد Compile.

## أزرار النقاط / Waypoint buttons

تحت الخريطة زرّا **[+]** أخضر و**[−]** أحمر مرسومان كمؤشر بصري. الإضافة والحذف يكونان بمفتاحي **P** (إضافة نقطة بمكانك) و**O** (حذف أقرب نقطة):

- **كيبورد:** اضغط P / O مباشرة.
- **لمس (تابلت):** من داخل اللعبة **Options > Controls > Touch Controls** عدّل التخطيط (MCPE أو GoyControl)، وأضف زرًا مخصصًا مربوطًا بمفتاح **P** وحطّه فوق زر [+]، وزرًا ثانيًا بمفتاح **O** فوق زر [−]، مع إيقاف Pass-Thru، ثم احفظ. كذا الضغطة تضيف نقطة بدون ما تتحرك الكاميرا.

النقطة تنحفظ باسم تلقائي «نقطة 1»، «نقطة 2»... مع رسالة تأكيد في الشات، وتُحفظ في ملف داخل مجلد بيانات المود وتُصفّى حسب البُعد (نقاط العالم العادي لا تظهر في النذر والعكس).

## حدود معروفة / Known limits

- **علامات الكائنات** (وحوش/حيوانات/لاعبون) موقوفة مؤقتًا: واجهة قراءة الكائنات مختلفة بين Sunrise Nightly وStarling 0.9.3 ولا توجد صيغة مشتركة؛ ترجع عند تحديث Starling.
- **القائمة الدائرية ليد التحكم:** لا يمكن إضافة إجراءات مود داخلها حاليًا (خاناتها للإجراءات الجاهزة فقط).
- **النذر:** الخريطة ترسم أول سطح فوقك، فغالبًا ترى ألوان السقف بدل الأرض. الكهوف في العالم العادي لها وضع طبقة تلقائي من v0.5.3. الإند يعمل بشكل طبيعي.
- لا توجد شاشة خريطة عالم كبيرة بعد (مخطط لها).

## البناء من المصدر / Build from source

```bash
cargo sunrise-mod check
cargo sunrise-mod build
# الناتج: target/sunrise-mod/atlascraft.smod
```

الكود كله في `src/lib.rs`، والبيان في `sunrise-mod.toml`. لا تعدّل تثبيتات `[native]` يدويًا؛ الأداة تديرها.

## الوثائق / Docs

- [docs/FEATURE_SPEC.md](docs/FEATURE_SPEC.md) — المواصفات: المنفّذ والمخطط
- [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) — التوافق واختلافات الواجهة
- [docs/BUILD_CHECKLIST.md](docs/BUILD_CHECKLIST.md) — خطوات الفحص والبناء والتجميع
