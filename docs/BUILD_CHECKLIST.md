# Build & test checklist — قائمة الفحص والبناء

## بناء الحزمة / Build the package

- [ ] تثبيت Rust وأداة `cargo sunrise-mod` الرسمية
- [ ] `cargo sunrise-mod check` — ينجح بدون أخطاء
- [ ] `cargo sunrise-mod build` — ينتج `target/sunrise-mod/atlascraft.smod`
- [ ] رفع رقم `version` في `sunrise-mod.toml` عند كل إصدار (لا تعدّل تثبيتات `[native]` يدويًا)

## قبل أي ميزة جديدة / Before new features

- [ ] التحقق أن كل واجهة جديدة موجودة في Starling 0.9.3 أيضًا، لا في Nightly فقط
      (راجع docs/COMPATIBILITY.md — اختلافات الواجهة تستبعد المود عند Compile)
- [ ] لا تخمين أسماء خطافات؛ تُبحث بأداة `cargo sunrise-mod hooks`

## تجربة على الجهاز / On-device test

- [ ] استيراد `.smod` في Starling 0.9.3
- [ ] Options > Mods > Compile — ينتهي بدون رسالة "Left out"
- [ ] Restart now ثم دخول عالم: الخريطة والإحداثيات والسهم ظاهرة
- [ ] إضافة نقطة بـP (أو زر اللمس المخصص) وحذفها بـO، والتأكد من بقائها بعد إعادة التشغيل
- [ ] ملاحظة الأداء على التابلت أثناء الحركة السريعة
