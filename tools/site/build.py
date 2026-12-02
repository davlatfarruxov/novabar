#!/usr/bin/env python3
"""Generate the NovaBar landing page in every language.

    python3 tools/site/build.py          # write site/index.html, site/uz/, site/ru/, sitemap
    python3 tools/site/build.py --check  # fail if the committed pages are out of date (CI)

Layout lives in `page()`; every visible string lives in `TEXT`. Add a language
by adding an entry to `LANGS` and `TEXT` with the same keys.
"""

import html
import re
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site"
BASE = "https://davlatfarruxov.github.io/novabar/"
REPO = "https://github.com/davlatfarruxov/novabar"
RELEASE = REPO + "/releases/latest"
LASTMOD = "2026-12-02"
VERSION = "0.1.0"

# code, path under the site, og:locale, language name in itself
LANGS = [
    ("en", "", "en_US", "English"),
    ("uz", "uz/", "uz_UZ", "O‘zbekcha"),
    ("ru", "ru/", "ru_RU", "Русский"),
]

CATEGORIES = ["system", "productivity", "internet", "media", "developer", "ai"]

TEXT = {
    "en": {
        "title": "NovaBar — Free Widget Dock for Windows 10 & 11 (Open Source)",
        "description": "Free, open-source widget dock for Windows 10 and 11: 32 widgets for CPU, GPU, RAM, weather, to-do, Pomodoro and media in a fast native app. No telemetry.",
        "og_title": "NovaBar — Free Widget Dock for Windows 10 & 11",
        "og_description": "A beautiful, native widget dock for Windows: system monitors, weather, to-do, Pomodoro, media controls and more. Open source, local-first, no telemetry.",
        "tw_description": "Native Rust widget dock for Windows. 32 widgets, 0.16% idle CPU, local-first, open source.",
        "og_alt": "The NovaBar dock expanded at the top of a Windows desktop, showing clock, weather, CPU, memory and to-do widgets",
        "skip": "Skip to content",
        "home": "NovaBar home",
        "nav": ["Features", "Widgets", "Privacy", "Plugins", "FAQ"],
        "nav_label": "Main",
        "lang_label": "Language",
        "eyebrow": "Free & open source · Windows 10 & 11",
        "h1": "The widget dock Windows was missing",
        "lead": "NovaBar sits quietly at the edge of your screen and opens into live widgets when you need them: system monitors, weather, to-dos, Pomodoro, media and more. Native, fast and private.",
        "download": "Download for Windows",
        "see": "See what it does",
        "meta": "64-bit installer · about 11 MB · no admin rights needed",
        "hero_alt": "NovaBar on a Windows desktop: the expanded dock shows clock, Tashkent weather, CPU, memory and to-do cards; below, the compact pill shows the same values in one line",
        "stats": ["idle CPU (one core)", "memory while idle", "built-in widgets", "telemetry or tracking"],
        "stats_note": "CPU and memory measured on every build on a Windows CI virtual machine (release build, software renderer, default widgets).",
        "features_title": "Everything at a glance, nothing in the way",
        "features_sub": "A compact pill shows the essentials. Hover, click or press <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>N</kbd> and it opens into full cards. It never steals focus from the app you're typing in.",
        "features": [
            ("Native and lightweight", "Written in Rust with a GPU-accelerated native UI. No Electron, no browser engine, no background web server."),
            ("Feels like Windows", "Acrylic and Mica materials, dark and light themes that follow Windows, per-monitor DPI, multiple displays, top or bottom edge."),
            ("Stays out of the way", "Hides automatically while a fullscreen game or video is focused. Not in the taskbar, not in Alt+Tab, always on top."),
            ("Real data, never guessed", "When a sensor or service isn't available, the card says so instead of showing a fake 0 %. Integrations use official APIs only."),
            ("Private by design", "No account, no telemetry. Keys live in Windows Credential Manager, and your notes and layout live in a local database."),
            ("Extensible with plugins", "Add your own widgets as sandboxed WebAssembly plugins. They can't touch your files or network unless you allow specific hosts."),
        ],
        "compact_title": "A pill when you're working, cards when you look",
        "compact_sub": "The collapsed dock is one line of live values. Pin it open, drag cards to reorder, resize them, or move the dock to the bottom of the screen.",
        "compact_checks": [
            ("Global shortcuts.", "Expand with Ctrl+Alt+N, hide with Ctrl+Alt+H, or set your own."),
            ("Notifications.", "Timers and Pomodoro sessions alert you through Windows notifications and respect quiet hours."),
            ("Launch at sign-in", "and remember the display you put it on."),
        ],
        "compact_alt": "The collapsed NovaBar pill showing time, weather, CPU, memory and open to-dos",
        "widgets_title": "32 widgets, ready out of the box",
        "widgets_sub": "Add as many as you like from the gallery. Every widget has its own settings, and previews show your live data before you add them.",
        "categories": {
            "system": ("System", ["CPU usage", "GPU usage", "RAM usage", "CPU temperature", "GPU temperature", "Disk usage", "Network speed", "Battery", "Wi-Fi", "Brightness"]),
            "productivity": ("Productivity", ["Clock", "Calendar", "Notes", "To-do", "Pomodoro", "Stopwatch", "Countdown", "Daily goals"]),
            "internet": ("Internet", ["Weather", "Currency rates", "Gmail", "Google Calendar events"]),
            "media": ("Media", ["Now playing", "Volume", "Spotify"]),
            "developer": ("Developer", ["GitHub activity", "Deployment status", "Uptime monitor", "Git repository"]),
            "ai": ("AI", ["Anthropic API usage", "OpenAI API usage", "DeepSeek balance"]),
        },
        "customize_title": "Make it yours in seconds",
        "customize_sub": "The Customize window shows every widget with a live preview. Add, remove, reorder and configure them, then pick a theme.",
        "customize_checks": [
            ("Themes.", "Dark, light or follow Windows, plus your own color themes as simple JSON files."),
            ("Materials.", "NovaBar glass, Windows Acrylic or Mica."),
            ("Accounts.", "Connect Gmail, Google Calendar or Spotify with a secure browser sign-in."),
        ],
        "gallery_alt": "The NovaBar Customize window: a gallery of widget cards with live previews and the list of widgets currently in the dock",
        "privacy_title": "Local-first, private, secure",
        "privacy_sub": "NovaBar is built so that your data never needs to leave your PC.",
        "privacy": [
            ("No telemetry", "NovaBar never phones home. Integrations contact only the services you add."),
            ("Keys in Credential Manager", "API keys and sign-ins are stored by Windows, never in config files, the database or logs."),
            ("No admin rights", "A per-user installer and a normal user process. Nothing runs elevated."),
            ("HTTPS only", "Every integration uses HTTPS with your system's certificate store and strict size limits."),
            ("OAuth done right", "Google and Spotify sign-in use PKCE in your own browser, with read-only scopes where possible. NovaBar never sees your password."),
            ("Verified updates", "When auto-update is enabled, every package is checked against an Ed25519 signature and a SHA-256 hash before it installs."),
        ],
        "plugins_title": "Build your own widget",
        "plugins_sub": "Write a widget in Rust, compile it to WebAssembly and drop it in the plugins folder. NovaBar runs it in a sandbox.",
        "plugins_checks": [
            ("Safe by default.", "No files, network, processes or clock access."),
            ("Explicit permissions.", "System readings or HTTPS to listed hosts only, shown to the user."),
            ("Bounded.", "CPU-time and memory limits stop runaway plugins."),
        ],
        "plugins_link": "Read the plugin guide",
        "code_label": "Example plugin code in Rust",
        "faq_title": "Frequently asked questions",
        "faq": [
            ("Is NovaBar free?", "Yes. NovaBar is free and open source under the MIT or Apache-2.0 license. There are no ads, accounts or paid tiers."),
            ("Which languages does NovaBar support?", "English, Uzbek and Russian. NovaBar follows your Windows display language, and you can switch at any time in Settings → Appearance → Language, without restarting."),
            ("Which versions of Windows does NovaBar support?", "Windows 10 and Windows 11, 64-bit. Acrylic and Mica materials need Windows 11 22H2 or later; older versions use NovaBar's own glass style."),
            ("Does NovaBar need administrator rights?", "No. The installer is per-user and installs into your own AppData folder, and the app runs without elevation."),
            ("Does NovaBar collect data or send telemetry?", "No. NovaBar has no telemetry. Your widgets and notes are stored in a local database, API keys are kept in Windows Credential Manager, and integrations only contact the services you add."),
            ("Why does Windows SmartScreen warn about an unknown publisher?", "The installer is not code-signed yet. You can verify the download against the SHA-256 checksums published with each release, then choose More info and Run anyway."),
            ("How much CPU and memory does NovaBar use?", "On a Windows CI virtual machine, the release build used 0.16% of one CPU core and about 40 MB of memory while idle with the software renderer. This is measured automatically on every build."),
            ("Can I create my own widgets?", "Yes. Widgets can be written as sandboxed WebAssembly plugins using the Rust SDK. Plugins have no file or network access unless their manifest asks for specific hosts."),
        ],
        "final_title": "Give your desktop superpowers",
        "final_sub": "Free, open source and about 11 MB. Install in seconds, no admin rights needed.",
        "final_download": "Download NovaBar for Windows",
        "star": "Star on GitHub",
        "footer": "© 2026 NovaBar contributors · MIT or Apache-2.0",
        "footer_label": "Footer",
        "footer_links": ["Source code", "Releases", "Connect accounts", "Plugins", "Report an issue"],
        "feature_list": [
            "Expandable widget dock at the top or bottom of the screen",
            "CPU, GPU, RAM, disk, network, battery, Wi-Fi and temperature monitors",
            "Clock, calendar, notes, to-do, Pomodoro, stopwatch, countdown and daily goals",
            "Now playing, volume and screen brightness controls",
            "Weather, currency, Gmail, Google Calendar and Spotify",
            "GitHub, deployment status, uptime and git repository widgets",
            "Anthropic, OpenAI and DeepSeek API usage",
            "Sandboxed WebAssembly plugins",
            "Dark and light themes, Acrylic and Mica materials",
            "No telemetry; credentials in Windows Credential Manager",
        ],
        "preview_hint": "Interactive preview · hover the dock",
        "marquee_label": "All built-in widgets",
        "pomo": ("Focus with Pomodoro", "Focus and break timers with rounds, auto-start and a Windows notification at every change."),
        "media": ("Control your music", "See what's playing in Spotify, your browser or any media app, and skip tracks without switching windows."),
        "app_description": "A free, open-source widget dock for Windows 10 and 11 with system monitors, productivity widgets, media controls and integrations, written in Rust.",
    },
    "uz": {
        "title": "NovaBar — Windows 10 va 11 uchun bepul vidjetlar paneli",
        "description": "Windows 10 va 11 uchun bepul, ochiq kodli vidjetlar paneli: CPU, GPU, RAM, ob-havo, vazifalar, Pomodoro va media uchun 32 ta vidjet. Tez, telemetriyasiz.",
        "og_title": "NovaBar — Windows uchun bepul vidjetlar paneli",
        "og_description": "Windows uchun chiroyli va tezkor vidjetlar paneli: tizim ko‘rsatkichlari, ob-havo, vazifalar, Pomodoro, media boshqaruvi va boshqalar. Ochiq kodli, telemetriyasiz.",
        "tw_description": "Rust’da yozilgan Windows vidjetlar paneli. 32 ta vidjet, bo‘sh turganda 0,16% CPU, ochiq kodli.",
        "og_alt": "Windows ish stolining yuqorisida ochilgan NovaBar paneli: soat, ob-havo, CPU, xotira va vazifalar vidjetlari",
        "skip": "Asosiy qismga o‘tish",
        "home": "NovaBar bosh sahifasi",
        "nav": ["Imkoniyatlar", "Vidjetlar", "Maxfiylik", "Plaginlar", "Savollar"],
        "nav_label": "Asosiy menyu",
        "lang_label": "Til",
        "eyebrow": "Bepul va ochiq kodli · Windows 10 va 11",
        "h1": "Windows’ga yetishmagan vidjetlar paneli",
        "lead": "NovaBar ekran chetida jimgina turadi va kerak bo‘lganda jonli vidjetlarga ochiladi: tizim ko‘rsatkichlari, ob-havo, vazifalar, Pomodoro, media va boshqalar. Tez, yengil va maxfiy.",
        "download": "Windows uchun yuklab olish",
        "see": "Imkoniyatlarni ko‘rish",
        "meta": "64-bit o‘rnatuvchi · taxminan 11 MB · administrator huquqi kerak emas",
        "hero_alt": "Windows ish stolidagi NovaBar: ochilgan panelda soat, Toshkent ob-havosi, CPU, xotira va vazifalar kartalari; pastda yig‘ilgan panel shu qiymatlarni bir qatorda ko‘rsatadi",
        "stats": ["bo‘sh turganda CPU (bitta yadro)", "bo‘sh turganda xotira", "tayyor vidjet", "telemetriya yoki kuzatuv"],
        "stats_note": "CPU va xotira har bir yig‘ishda Windows CI virtual mashinasida o‘lchanadi (release build, dasturiy renderer, standart vidjetlar).",
        "features_title": "Hammasi bir qarashda, hech narsa xalaqit bermaydi",
        "features_sub": "Ixcham panel eng muhimini ko‘rsatadi. Sichqonchani olib boring, bosing yoki <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>N</kbd> ni bosing — u to‘liq kartalarga ochiladi. Siz yozayotgan dasturdan fokusni hech qachon tortib olmaydi.",
        "features": [
            ("Tez va yengil", "Rust’da yozilgan, GPU tezlatgichli native interfeys. Electron yo‘q, brauzer dvigateli yo‘q, fonda veb-server yo‘q."),
            ("Windows’ga mos", "Acrylic va Mica materiallari, Windows’ga moslashadigan qorong‘i va yorug‘ mavzular, har bir monitor uchun DPI, bir nechta ekran, yuqori yoki pastki chet."),
            ("Xalaqit bermaydi", "To‘liq ekranli o‘yin yoki video ochiq bo‘lganda avtomatik yashirinadi. Vazifalar panelida ham, Alt+Tab’da ham yo‘q, doim yuqorida."),
            ("Faqat haqiqiy ma’lumot", "Sensor yoki xizmat mavjud bo‘lmasa, karta soxta 0% o‘rniga shuni ochiq aytadi. Integratsiyalar faqat rasmiy API’lardan foydalanadi."),
            ("Maxfiylik birinchi o‘rinda", "Hisob yo‘q, telemetriya yo‘q. Kalitlar Windows Credential Manager’da, eslatmalar va sozlamalar esa kompyuteringizdagi mahalliy bazada saqlanadi."),
            ("Plaginlar bilan kengaytiriladi", "O‘z vidjetlaringizni xavfsiz WebAssembly plaginlari sifatida qo‘shing. Ular siz ruxsat bergan saytlardan tashqari fayl va tarmoqqa tegolmaydi."),
        ],
        "compact_title": "Ishlayotganda ixcham, qaraganda to‘liq",
        "compact_sub": "Yig‘ilgan panel — jonli qiymatlarning bitta qatori. Uni ochiq qoldiring, kartalarni sudrab tartiblang, o‘lchamini o‘zgartiring yoki panelni ekran pastiga ko‘chiring.",
        "compact_checks": [
            ("Tezkor tugmalar.", "Ochish — Ctrl+Alt+N, yashirish — Ctrl+Alt+H, yoki o‘zingiznikini belgilang."),
            ("Bildirishnomalar.", "Taymer va Pomodoro Windows bildirishnomalari orqali xabar beradi va “Bezovta qilmang” rejimini hurmat qiladi."),
            ("Kompyuter yoqilganda ishga tushadi", "va qaysi ekranga qo‘yganingizni eslab qoladi."),
        ],
        "compact_alt": "Yig‘ilgan NovaBar paneli: vaqt, ob-havo, CPU, xotira va ochiq vazifalar",
        "widgets_title": "32 ta vidjet, o‘rnatgan zahoti tayyor",
        "widgets_sub": "Galereyadan xohlagancha qo‘shing. Har bir vidjetning o‘z sozlamalari bor, qo‘shishdan oldin esa jonli ma’lumotlaringiz bilan oldindan ko‘rasiz.",
        "categories": {
            "system": ("Tizim", ["CPU yuklanishi", "GPU yuklanishi", "RAM", "CPU harorati", "GPU harorati", "Disk", "Internet tezligi", "Batareya", "Wi-Fi", "Ekran yorqinligi"]),
            "productivity": ("Samaradorlik", ["Soat", "Kalendar", "Eslatmalar", "Vazifalar", "Pomodoro", "Sekundomer", "Taymer", "Kunlik maqsadlar"]),
            "internet": ("Internet", ["Ob-havo", "Valyuta kurslari", "Gmail", "Google Kalendar"]),
            "media": ("Media", ["Hozir ijro etilmoqda", "Ovoz balandligi", "Spotify"]),
            "developer": ("Dasturchilar uchun", ["GitHub faolligi", "Deploy holati", "Sayt ishlashini kuzatish", "Git repozitoriy"]),
            "ai": ("Sun’iy intellekt", ["Anthropic API sarfi", "OpenAI API sarfi", "DeepSeek balansi"]),
        },
        "customize_title": "Bir necha soniyada o‘zingizga moslang",
        "customize_sub": "Sozlash oynasi har bir vidjetni jonli ko‘rinishda ko‘rsatadi. Qo‘shing, olib tashlang, tartiblang va sozlang, so‘ng mavzu tanlang.",
        "customize_checks": [
            ("Mavzular.", "Qorong‘i, yorug‘ yoki Windows’ga moslashuvchi, hamda oddiy JSON fayl ko‘rinishidagi o‘z rang mavzularingiz."),
            ("Materiallar.", "NovaBar shishasi, Windows Acrylic yoki Mica."),
            ("Hisoblar.", "Gmail, Google Kalendar yoki Spotify’ni brauzer orqali xavfsiz ulang."),
        ],
        "gallery_alt": "NovaBar sozlash oynasi: jonli ko‘rinishli vidjetlar galereyasi va paneldagi vidjetlar ro‘yxati",
        "privacy_title": "Ma’lumotlaringiz kompyuteringizda qoladi",
        "privacy_sub": "NovaBar ma’lumotlaringiz kompyuteringizdan chiqib ketishiga hojat qolmaydigan qilib qurilgan.",
        "privacy": [
            ("Telemetriya yo‘q", "NovaBar hech qayerga ma’lumot yubormaydi. Integratsiyalar faqat siz qo‘shgan xizmatlarga murojaat qiladi."),
            ("Kalitlar Credential Manager’da", "API kalitlari va hisoblar Windows tomonidan saqlanadi — hech qachon sozlama fayllari, baza yoki loglarda emas."),
            ("Administrator huquqi kerak emas", "Faqat joriy foydalanuvchi uchun o‘rnatiladi va oddiy jarayon sifatida ishlaydi."),
            ("Faqat HTTPS", "Har bir integratsiya tizim sertifikatlari bilan HTTPS orqali va qat’iy hajm cheklovlari bilan ishlaydi."),
            ("To‘g‘ri OAuth", "Google va Spotify’ga kirish o‘z brauzeringizda PKCE orqali, imkon qadar faqat o‘qish huquqi bilan. NovaBar parolingizni ko‘rmaydi."),
            ("Tekshirilgan yangilanishlar", "Avtomatik yangilanish yoqilganda har bir paket o‘rnatilishidan oldin Ed25519 imzosi va SHA-256 xeshi bilan tekshiriladi."),
        ],
        "plugins_title": "O‘z vidjetingizni yarating",
        "plugins_sub": "Vidjetni Rust’da yozing, WebAssembly’ga kompilyatsiya qiling va plaginlar papkasiga tashlang. NovaBar uni himoyalangan muhitda ishga tushiradi.",
        "plugins_checks": [
            ("Sukut bo‘yicha xavfsiz.", "Fayllar, tarmoq, jarayonlar va soatga kirish yo‘q."),
            ("Aniq ruxsatlar.", "Faqat tizim ko‘rsatkichlari yoki ro‘yxatdagi saytlarga HTTPS — foydalanuvchiga ko‘rsatiladi."),
            ("Cheklangan.", "CPU vaqti va xotira chegaralari nazoratdan chiqqan plaginni to‘xtatadi."),
        ],
        "plugins_link": "Plaginlar bo‘yicha qo‘llanma",
        "code_label": "Rust’dagi plagin namunasi",
        "faq_title": "Ko‘p beriladigan savollar",
        "faq": [
            ("NovaBar bepulmi?", "Ha. NovaBar MIT yoki Apache-2.0 litsenziyasi ostida bepul va ochiq kodli. Reklama, hisob yoki pullik tarif yo‘q."),
            ("Ilova o‘zbek tilidami?", "Ha. NovaBar o‘zbek, rus va ingliz tillarida ishlaydi. Til Windows tiliga qarab tanlanadi; uni Sozlamalar → Ko‘rinish → Til bo‘limida istalgan vaqtda, qayta ishga tushirmasdan o‘zgartirish mumkin."),
            ("Windows’ning qaysi versiyalari qo‘llab-quvvatlanadi?", "64-bitli Windows 10 va Windows 11. Acrylic va Mica materiallari Windows 11 22H2 yoki undan keyingi versiyani talab qiladi; eski versiyalarda NovaBar’ning o‘z shisha uslubi ishlatiladi."),
            ("Administrator huquqi kerakmi?", "Yo‘q. O‘rnatuvchi faqat joriy foydalanuvchi uchun, sizning AppData papkangizga o‘rnatadi va ilova administrator huquqisiz ishlaydi."),
            ("NovaBar ma’lumot yig‘adimi yoki telemetriya yuboradimi?", "Yo‘q. Vidjetlar va eslatmalar mahalliy bazada, API kalitlari Windows Credential Manager’da saqlanadi, integratsiyalar esa faqat siz qo‘shgan xizmatlarga murojaat qiladi."),
            ("Nega Windows SmartScreen “noma’lum nashriyotchi” deb ogohlantiradi?", "O‘rnatuvchi hali raqamli imzo bilan imzolanmagan. Yuklab olingan faylni har bir relizdagi SHA-256 nazorat yig‘indilari bilan tekshirib, so‘ng “Подробнее / More info” va “Run anyway” ni tanlashingiz mumkin."),
            ("NovaBar qancha CPU va xotira ishlatadi?", "Windows CI virtual mashinasida release build bo‘sh turganda bitta yadroning 0,16% ini va taxminan 40 MB xotirani ishlatdi (dasturiy renderer). Bu har bir yig‘ishda avtomatik o‘lchanadi."),
            ("O‘z vidjetimni yarata olamanmi?", "Ha. Rust SDK yordamida himoyalangan WebAssembly plaginlari yozish mumkin. Manifestda aniq saytlar so‘ralmasa, plaginlar fayl va tarmoqqa kira olmaydi."),
        ],
        "final_title": "Ish stolingizga yangi imkoniyatlar bering",
        "final_sub": "Bepul, ochiq kodli, taxminan 11 MB. Bir necha soniyada o‘rnatiladi, administrator huquqi kerak emas.",
        "final_download": "NovaBar’ni Windows uchun yuklab olish",
        "star": "GitHub’da yulduzcha bosing",
        "footer": "© 2026 NovaBar mualliflari · MIT yoki Apache-2.0",
        "footer_label": "Pastki menyu",
        "footer_links": ["Manba kodi", "Relizlar", "Hisoblarni ulash", "Plaginlar", "Xato haqida xabar berish"],
        "feature_list": [
            "Ekranning yuqori yoki pastki chetidagi ochiladigan vidjetlar paneli",
            "CPU, GPU, RAM, disk, tarmoq, batareya, Wi-Fi va harorat ko‘rsatkichlari",
            "Soat, kalendar, eslatmalar, vazifalar, Pomodoro, sekundomer, taymer va kunlik maqsadlar",
            "Hozir ijro etilayotgan media, ovoz va ekran yorqinligi boshqaruvi",
            "Ob-havo, valyuta, Gmail, Google Kalendar va Spotify",
            "GitHub, deploy holati, sayt ishlashi va git repozitoriy vidjetlari",
            "Anthropic, OpenAI va DeepSeek API sarfi",
            "Himoyalangan WebAssembly plaginlari",
            "Qorong‘i va yorug‘ mavzular, Acrylic va Mica materiallari",
            "Telemetriya yo‘q; kalitlar Windows Credential Manager’da",
        ],
        "preview_hint": "Interaktiv ko‘rinish · panel ustiga olib boring",
        "marquee_label": "Barcha tayyor vidjetlar",
        "pomo": ("Pomodoro bilan diqqat", "Diqqat va dam olish taymerlari: raundlar, avtomatik boshlash va har o‘zgarishda Windows bildirishnomasi."),
        "media": ("Musiqani boshqaring", "Spotify, brauzer yoki istalgan media dasturda nima ijro etilayotganini ko‘ring va oynani almashtirmasdan qo‘shiqni o‘tkazing."),
        "app_description": "Windows 10 va 11 uchun tizim ko‘rsatkichlari, samaradorlik vidjetlari, media boshqaruvi va integratsiyalarga ega bepul, ochiq kodli vidjetlar paneli. Rust’da yozilgan.",
    },
    "ru": {
        "title": "NovaBar — бесплатная панель виджетов для Windows 10 и 11",
        "description": "Бесплатная панель виджетов с открытым кодом для Windows 10 и 11: 32 виджета — CPU, GPU, RAM, погода, задачи, Pomodoro и медиа. Быстро, без телеметрии.",
        "og_title": "NovaBar — бесплатная панель виджетов для Windows",
        "og_description": "Красивая и быстрая панель виджетов для Windows: мониторинг системы, погода, задачи, Pomodoro, управление музыкой и многое другое. Открытый код, без телеметрии.",
        "tw_description": "Панель виджетов для Windows на Rust. 32 виджета, 0,16% CPU в простое, открытый код.",
        "og_alt": "Панель NovaBar, раскрытая в верхней части рабочего стола Windows: часы, погода, CPU, память и задачи",
        "skip": "Перейти к содержимому",
        "home": "Главная страница NovaBar",
        "nav": ["Возможности", "Виджеты", "Приватность", "Плагины", "Вопросы"],
        "nav_label": "Главное меню",
        "lang_label": "Язык",
        "eyebrow": "Бесплатно и с открытым кодом · Windows 10 и 11",
        "h1": "Панель виджетов, которой не хватало Windows",
        "lead": "NovaBar тихо живёт у края экрана и раскрывается в живые виджеты, когда они нужны: мониторинг системы, погода, задачи, Pomodoro, музыка и многое другое. Быстро, легко и приватно.",
        "download": "Скачать для Windows",
        "see": "Посмотреть возможности",
        "meta": "64-битный установщик · около 11 МБ · права администратора не нужны",
        "hero_alt": "NovaBar на рабочем столе Windows: в раскрытой панели — часы, погода в Ташкенте, CPU, память и задачи; ниже — компактная панель с теми же значениями в одну строку",
        "stats": ["CPU в простое (одно ядро)", "памяти в простое", "встроенных виджета", "телеметрии и слежки"],
        "stats_note": "CPU и память измеряются при каждой сборке на виртуальной машине Windows в CI (release-сборка, программный рендерер, стандартные виджеты).",
        "features_title": "Всё под рукой и ничего не мешает",
        "features_sub": "Компактная полоска показывает главное. Наведите курсор, нажмите или используйте <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>N</kbd> — и она раскроется в полноценные карточки. Фокус у программы, в которой вы печатаете, она не отбирает.",
        "features": [
            ("Нативно и легко", "Написано на Rust, интерфейс с ускорением на GPU. Никакого Electron, браузерного движка и фонового веб-сервера."),
            ("Выглядит как Windows", "Материалы Acrylic и Mica, тёмная и светлая темы вслед за Windows, DPI для каждого монитора, несколько экранов, верхний или нижний край."),
            ("Не мешает", "Автоматически прячется, когда открыта полноэкранная игра или видео. Нет на панели задач и в Alt+Tab, всегда поверх окон."),
            ("Только реальные данные", "Если датчик или сервис недоступен, карточка честно об этом пишет, а не показывает фальшивые 0%. Интеграции используют только официальные API."),
            ("Приватность по умолчанию", "Без аккаунта и телеметрии. Ключи хранятся в диспетчере учётных данных Windows, заметки и настройки — в локальной базе на вашем ПК."),
            ("Расширяется плагинами", "Добавляйте свои виджеты как изолированные плагины WebAssembly. Без вашего разрешения они не получат доступ к файлам и сети."),
        ],
        "compact_title": "Полоска, пока вы работаете, карточки — когда смотрите",
        "compact_sub": "Свёрнутая панель — одна строка живых значений. Закрепите её открытой, перетаскивайте карточки, меняйте их размер или перенесите панель вниз экрана.",
        "compact_checks": [
            ("Горячие клавиши.", "Раскрыть — Ctrl+Alt+N, скрыть — Ctrl+Alt+H, или задайте свои."),
            ("Уведомления.", "Таймеры и Pomodoro напоминают через уведомления Windows и учитывают режим «Не беспокоить»."),
            ("Запуск при входе в систему", "и запоминание экрана, на котором стоит панель."),
        ],
        "compact_alt": "Свёрнутая панель NovaBar: время, погода, CPU, память и открытые задачи",
        "widgets_title": "32 виджета сразу после установки",
        "widgets_sub": "Добавляйте сколько угодно из галереи. У каждого виджета свои настройки, а превью показывает ваши живые данные ещё до добавления.",
        "categories": {
            "system": ("Система", ["Загрузка CPU", "Загрузка GPU", "Оперативная память", "Температура CPU", "Температура GPU", "Диск", "Скорость сети", "Батарея", "Wi-Fi", "Яркость экрана"]),
            "productivity": ("Продуктивность", ["Часы", "Календарь", "Заметки", "Задачи", "Pomodoro", "Секундомер", "Таймер", "Цели на день"]),
            "internet": ("Интернет", ["Погода", "Курсы валют", "Gmail", "Google Календарь"]),
            "media": ("Медиа", ["Сейчас играет", "Громкость", "Spotify"]),
            "developer": ("Для разработчиков", ["Активность GitHub", "Статус деплоя", "Мониторинг доступности", "Git-репозиторий"]),
            "ai": ("ИИ", ["Расходы Anthropic API", "Расходы OpenAI API", "Баланс DeepSeek"]),
        },
        "customize_title": "Настройте под себя за секунды",
        "customize_sub": "В окне настройки каждый виджет показан с живым превью. Добавляйте, удаляйте, меняйте порядок и настройки, затем выберите тему.",
        "customize_checks": [
            ("Темы.", "Тёмная, светлая или как в Windows, а также свои цветовые темы в простых JSON-файлах."),
            ("Материалы.", "Стекло NovaBar, Windows Acrylic или Mica."),
            ("Аккаунты.", "Подключайте Gmail, Google Календарь или Spotify через безопасный вход в браузере."),
        ],
        "gallery_alt": "Окно настройки NovaBar: галерея виджетов с живым превью и список виджетов на панели",
        "privacy_title": "Локально, приватно, безопасно",
        "privacy_sub": "NovaBar устроен так, что вашим данным незачем покидать ваш компьютер.",
        "privacy": [
            ("Без телеметрии", "NovaBar никуда не отправляет данные. Интеграции обращаются только к сервисам, которые добавили вы."),
            ("Ключи в диспетчере учётных данных", "API-ключи и входы хранит Windows — никогда в файлах настроек, базе данных или логах."),
            ("Без прав администратора", "Установка только для текущего пользователя и обычный процесс. Ничего не запускается с повышенными правами."),
            ("Только HTTPS", "Каждая интеграция работает по HTTPS с системными сертификатами и строгими ограничениями размера."),
            ("Правильный OAuth", "Вход в Google и Spotify — через PKCE в вашем браузере, по возможности только на чтение. NovaBar не видит ваш пароль."),
            ("Проверенные обновления", "Если автообновление включено, каждый пакет перед установкой проверяется по подписи Ed25519 и хешу SHA-256."),
        ],
        "plugins_title": "Создайте свой виджет",
        "plugins_sub": "Напишите виджет на Rust, скомпилируйте в WebAssembly и положите в папку плагинов. NovaBar запустит его в изолированной среде.",
        "plugins_checks": [
            ("Безопасно по умолчанию.", "Нет доступа к файлам, сети, процессам и часам."),
            ("Явные разрешения.", "Только показатели системы или HTTPS к указанным сайтам — пользователь это видит."),
            ("С ограничениями.", "Лимиты процессорного времени и памяти останавливают зависший плагин."),
        ],
        "plugins_link": "Руководство по плагинам",
        "code_label": "Пример плагина на Rust",
        "faq_title": "Частые вопросы",
        "faq": [
            ("NovaBar бесплатный?", "Да. NovaBar бесплатный и с открытым кодом по лицензии MIT или Apache-2.0. Без рекламы, аккаунтов и платных тарифов."),
            ("Приложение на русском языке?", "Да. NovaBar работает на русском, узбекском и английском. Язык выбирается по языку Windows, а сменить его можно в любой момент в Настройки → Внешний вид → Язык, без перезапуска."),
            ("Какие версии Windows поддерживаются?", "64-битные Windows 10 и Windows 11. Материалам Acrylic и Mica нужна Windows 11 22H2 или новее; в более старых версиях используется собственный стеклянный стиль NovaBar."),
            ("Нужны ли права администратора?", "Нет. Установщик ставит программу только для текущего пользователя в вашу папку AppData, и она работает без повышенных прав."),
            ("NovaBar собирает данные или отправляет телеметрию?", "Нет. Виджеты и заметки хранятся в локальной базе, API-ключи — в диспетчере учётных данных Windows, а интеграции обращаются только к добавленным вами сервисам."),
            ("Почему Windows SmartScreen предупреждает о неизвестном издателе?", "Установщик пока не подписан цифровой подписью. Сверьте загруженный файл с контрольными суммами SHA-256 из релиза, затем нажмите «Подробнее» и «Выполнить в любом случае»."),
            ("Сколько CPU и памяти использует NovaBar?", "На виртуальной машине Windows в CI release-сборка в простое использовала 0,16% одного ядра и около 40 МБ памяти (программный рендерер). Это измеряется автоматически при каждой сборке."),
            ("Можно создать свой виджет?", "Да. Виджеты можно писать как изолированные плагины WebAssembly с помощью Rust SDK. Без явного указания сайтов в манифесте у плагинов нет доступа к файлам и сети."),
        ],
        "final_title": "Дайте рабочему столу суперсилы",
        "final_sub": "Бесплатно, с открытым кодом, около 11 МБ. Установка за секунды, без прав администратора.",
        "final_download": "Скачать NovaBar для Windows",
        "star": "Поставить звезду на GitHub",
        "footer": "© 2026 авторы NovaBar · MIT или Apache-2.0",
        "footer_label": "Нижнее меню",
        "footer_links": ["Исходный код", "Релизы", "Подключение аккаунтов", "Плагины", "Сообщить об ошибке"],
        "feature_list": [
            "Раскрывающаяся панель виджетов у верхнего или нижнего края экрана",
            "Мониторинг CPU, GPU, RAM, диска, сети, батареи, Wi-Fi и температур",
            "Часы, календарь, заметки, задачи, Pomodoro, секундомер, таймер и цели на день",
            "Сейчас играет, громкость и яркость экрана",
            "Погода, валюты, Gmail, Google Календарь и Spotify",
            "Виджеты GitHub, статуса деплоя, доступности сайтов и git-репозитория",
            "Расходы Anthropic, OpenAI и DeepSeek API",
            "Изолированные плагины WebAssembly",
            "Тёмная и светлая темы, материалы Acrylic и Mica",
            "Без телеметрии; ключи в диспетчере учётных данных Windows",
        ],
        "preview_hint": "Интерактивный превью · наведите на панель",
        "marquee_label": "Все встроенные виджеты",
        "pomo": ("Фокус с Pomodoro", "Таймеры работы и отдыха с раундами, автозапуском и уведомлением Windows при каждой смене."),
        "media": ("Управляйте музыкой", "Смотрите, что играет в Spotify, браузере или любом плеере, и переключайте треки, не меняя окно."),
        "app_description": "Бесплатная панель виджетов с открытым кодом для Windows 10 и 11: мониторинг системы, виджеты продуктивности, управление медиа и интеграции. Написана на Rust.",
    },
}

ICONS = [
    '<path d="M13 2 4 14h7l-1 8 9-12h-7z"/>',
    '<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>',
    '<path d="M4 6h16M4 12h10M4 18h7"/><circle cx="18" cy="16" r="3"/>',
    '<path d="M3 12a9 9 0 1 0 18 0 9 9 0 0 0-18 0z"/><path d="M12 7v5l3 2"/>',
    '<path d="M12 3 4 6v6c0 4.4 3.4 8.3 8 9 4.6-.7 8-4.6 8-9V6z"/>',
    '<path d="M10 3H5a2 2 0 0 0-2 2v5h3a2 2 0 1 1 0 4H3v5a2 2 0 0 0 2 2h5v-3a2 2 0 1 1 4 0v3h5a2 2 0 0 0 2-2v-5h-3a2 2 0 1 1 0-4h3V5a2 2 0 0 0-2-2h-5v3a2 2 0 1 1-4 0z"/>',
]

GITHUB_SVG = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 .5a11.5 11.5 0 0 0-3.64 22.41c.58.1.79-.25.79-.56v-2c-3.2.7-3.88-1.38-3.88-1.38-.53-1.33-1.28-1.69-1.28-1.69-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.71 1.26 3.37.96.1-.75.4-1.26.73-1.55-2.56-.29-5.25-1.28-5.25-5.69 0-1.26.45-2.29 1.19-3.1-.12-.29-.52-1.46.11-3.05 0 0 .97-.31 3.17 1.18a11 11 0 0 1 5.77 0c2.2-1.49 3.17-1.18 3.17-1.18.63 1.59.23 2.76.11 3.05.74.81 1.19 1.84 1.19 3.1 0 4.42-2.7 5.39-5.27 5.68.41.36.78 1.06.78 2.14v3.17c0 .31.21.67.8.56A11.5 11.5 0 0 0 12 .5z"/></svg>'
WINDOWS_SVG = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M3 5.1 10.4 4v7.2H3zm0 13.8 7.4 1.1v-7.1H3zM11.3 3.9 21 2.5v8.7h-9.7zm0 16.2 9.7 1.4v-8.6h-9.7z"/></svg>'

CODE = """<span class="k">use</span> novabar_plugin_sdk::*;

<span class="k">struct</span> Hello { now_ms: i64 }

<span class="k">impl</span> Plugin <span class="k">for</span> Hello {
    <span class="k">fn</span> init(_: &amp;Value, _: Option&lt;&amp;Value&gt;) -&gt; Self {
        Hello { now_ms: 0 }
    }
    <span class="k">fn</span> update(&amp;<span class="k">mut</span> self, ctx: &amp;Update) {
        self.now_ms = ctx.now_ms;
    }
    <span class="k">fn</span> view(&amp;self) -&gt; View {
        View {
            title: <span class="s">"Hello"</span>.into(),
            value: format!(<span class="s">"{}"</span>, self.now_ms / 1000),
            ..Default::default()
        }
    }
}

export_plugin!(Hello); <span class="c">// cargo xtask plugin ./hello</span>"""

STATS = ["0.16 %", "~40 MB", "32", "0"]
STATS_LOCAL = {"uz": ["0,16 %", "~40 MB", "32", "0"], "ru": ["0,16 %", "~40 МБ", "32", "0"]}


def e(s):
    """Escape text for HTML (quotes too, so it is safe in attributes)."""
    return html.escape(s, quote=True)


def checks(items):
    return "\n".join(f"          <li><strong>{e(a)}</strong> {e(b)}</li>" for a, b in items)


def ld_json(obj):
    # "</" can never appear inside the script element.
    return json.dumps(obj, ensure_ascii=False, indent=2).replace("</", "<\\/")


CHIP_ICONS = {
    "clock": '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
    "cloud": '<path d="M7.5 18a4 4 0 0 1-.5-8 5.5 5.5 0 0 1 10.5 1.5 3.25 3.25 0 0 1 0 6.5z"/>',
    "cpu": '<rect x="6" y="6" width="12" height="12" rx="2"/><path d="M9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3"/>',
    "ram": '<rect x="3" y="7" width="18" height="10" rx="1.5"/><path d="M7 11h2M11 11h2M15 11h2"/>',
    "todo": '<path d="M9 6h11M9 12h11M9 18h11"/><path d="M4 6h.01M4 12h.01M4 18h.01"/>',
}
LOCK = '<svg viewBox="0 0 24 24"><rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/></svg>'
KEY = '<svg viewBox="0 0 24 24"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>'

SCRIPT = """<script>
(function(){
var d=document.documentElement;d.classList.add('js');
var still=matchMedia('(prefers-reduced-motion: reduce)').matches;
var io=new IntersectionObserver(function(es){es.forEach(function(e){if(e.isIntersecting){e.target.classList.add('in');io.unobserve(e.target)}})},{rootMargin:'0px 0px -8% 0px'});
document.querySelectorAll('.rv').forEach(function(el){io.observe(el)});
var stage=document.querySelector('.stage'),sc=document.querySelector('.scaler'),dock=document.querySelector('.dock');
function fit(){sc.style.setProperty('--s',Math.min(1,stage.clientWidth*0.94/1000))}
fit();addEventListener('resize',fit);
function two(n){return(n<10?'0':'')+n}
function tick(){var n=new Date(),t=two(n.getHours())+':'+two(n.getMinutes());
document.querySelectorAll('[data-time]').forEach(function(el){el.textContent=t});
var dt=document.querySelector('[data-date]');if(dt&&window.NB_DATES){var D=NB_DATES;dt.textContent=D.fmt.replace('{}',D.d[n.getDay()]).replace('{}',D.dm.replace('{}',n.getDate()).replace('{}',D.m[n.getMonth()]))}}
tick();setInterval(tick,10000);
var pts=[],cpu=document.querySelector('[data-cpu]'),cpuc=document.querySelector('[data-cpu-chip]'),path=document.querySelector('.spark path');
for(var i=0;i<24;i++)pts.push(3+Math.random()*3);
function spark(){pts.shift();var last=pts[pts.length-1];pts.push(Math.max(1,Math.min(14,last+(Math.random()-.5)*4)));
var dd=pts.map(function(v,i){return(i?'L':'M')+(i*200/23).toFixed(1)+' '+(44-v*2.6).toFixed(1)}).join(' ');
path.setAttribute('d',dd);var v=Math.round(pts[pts.length-1])+'%';cpu.textContent=v;cpuc.textContent=v}
spark();if(!still)setInterval(spark,1500);
if(still){dock.classList.add('open');return}
var hover=false,timer;
function cycle(open){if(hover)return;dock.classList.toggle('open',open);timer=setTimeout(function(){cycle(!open)},open?5200:2600)}
timer=setTimeout(function(){cycle(true)},1400);
stage.addEventListener('mouseenter',function(){hover=true;clearTimeout(timer);dock.classList.add('open')});
stage.addEventListener('mouseleave',function(){hover=false;timer=setTimeout(function(){cycle(false)},900)});
})();
</script>"""


def chip(icon, text, attr=""):
    return f'<span class="chip"><svg viewBox="0 0 24 24">{CHIP_ICONS[icon]}</svg><span{attr}>{text}</span></span>'


def load_po(code):
    """The app's own catalog, so the demo uses exactly the app's wording."""
    if code == "en":
        return {}
    text = (ROOT / f"locales/{code}/LC_MESSAGES/novabar-ui.po").read_text(encoding="utf-8")
    out = {}
    for block in re.split(r"\n\s*\n", text):
        mid = re.search(r'^msgid "((?:[^"\\]|\\.)*)"', block, re.M)
        strs = re.findall(r'^msgstr(?:\[\d\])? "((?:[^"\\]|\\.)*)"', block, re.M)
        if mid and mid.group(1) and strs:
            out[mid.group(1)] = [x.replace('\\"', '"') for x in strs]
    return out


def plural_index(code, n):
    if code == "ru":
        m10, m100 = n % 10, n % 100
        return 0 if m10 == 1 and m100 != 11 else 1 if 2 <= m10 <= 4 and not 12 <= m100 <= 14 else 2
    return 0 if n == 1 else 1


DEMO = {
    # Sample user content and the city name per language.
    "en": {"city": "Tashkent", "tasks": ["Ship v0.1.0 release", "Review pull requests", "Write the plugin docs", "Call the design team"]},
    "uz": {"city": "Toshkent", "tasks": ["v0.1.0 relizini chiqarish", "Pull requestʼlarni koʻrib chiqish", "Plaginlar qoʻllanmasini yozish", "Jamoa bilan qoʻngʻiroq"]},
    "ru": {"city": "Ташкент", "tasks": ["Выпустить релиз v0.1.0", "Проверить pull request", "Написать документацию", "Созвон с командой"]},
}


def demo_dock(t, code):
    # The demo shows the app's real interface in this page's language,
    # translated with the app's own catalogs (locales/).
    po = load_po(code)
    def tr(en):
        return po.get(en, [en])[0] or en
    def trn(one, other, n):
        forms = po.get(one)
        if forms:
            return forms[min(plural_index(code, n), len(forms) - 1)].replace("{}", str(n))
        return (one if n == 1 else other).replace("{}", str(n))
    def fill(tpl, *args):
        out = tr(tpl)
        for a in args:
            out = out.replace("{}", str(a), 1)
        return out
    gb = tr("GB")
    d = DEMO[code]
    cond = tr("Overcast")
    tasks = "".join(f'<li{" class=\"done\"" if i == 0 else ""}>{e(x)}</li>' for i, x in enumerate(d["tasks"]))
    return f"""<div class="stage" aria-label="{e(t["hero_alt"])}" role="img">
        <div class="scaler">
          <div class="dock" aria-hidden="true">
            <div class="row"><span class="orb"></span>{chip("clock", "15:15", " data-time")}{chip("cloud", e("11° " + cond))}{chip("cpu", "2%", " data-cpu-chip")}{chip("ram", "31%")}{chip("todo", e(fill("{} to do", 3)))}</div>
            <div class="head"><span class="t"><span class="orb"></span>NovaBar</span><small>{e(tr("Click to pin / unpin"))}</small></div>
            <div class="cards">
              <div class="wc"><h4>{e(tr("Clock"))}</h4><div class="v" data-time>15:15</div><div class="d" data-date></div><div class="bar"><i style="width:62%"></i></div></div>
              <div class="wc"><h4>{e(d["city"])}</h4><div class="v">11°C</div><div class="d">{e(cond + fill(" · H {}° L {}°", 14, 6))}</div></div>
              <div class="wc"><h4>CPU</h4><div class="v" data-cpu>2%</div><div class="d">{e(trn("{} logical core", "{} logical cores", 8))}</div><svg class="spark" viewBox="0 0 200 46" preserveAspectRatio="none"><defs><linearGradient id="sg" x1="0" x2="1"><stop offset="0" stop-color="#8b7bff"/><stop offset="1" stop-color="#42d9f4"/></linearGradient></defs><path d="M0 36 L200 36" fill="none" stroke="url(#sg)" stroke-width="2" vector-effect="non-scaling-stroke"/></svg><div class="bar"><i style="width:4%"></i></div></div>
              <div class="wc"><h4>{e(tr("Memory"))}</h4><div class="v">9.8 {e(gb)}</div><div class="d">{e(fill("of {} · {}", "32 " + gb, "31%"))}</div><div class="bar"><i style="width:31%"></i></div></div>
              <div class="wc"><h4>{e(tr("To-do"))} <span style="margin-left:auto;font-weight:400;color:#7d82a3">{e(fill("{} open · {} done", 3, 1))}</span></h4><ul class="todo">{tasks}</ul></div>
            </div>
          </div>
        </div>
        <div class="taskbar"></div>
        <span class="hint">{e(t["preview_hint"])}</span>
      </div>"""


def demo_dates(code):
    """Weekday and month names for the live demo clock, from the app catalog."""
    po = load_po(code)
    def tr(en):
        return po.get(en, [en])[0] or en
    days = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]
    months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
    of = [tr("of " + m) if tr("of " + m) != "of " + m else m for m in months]
    return {"d": [tr(x) for x in days], "m": of, "fmt": tr("{}, {}"), "dm": tr("{} {}")}


def page(code, path, locale, t):
    url = BASE + path
    up = "../" if path else ""
    stats = STATS_LOCAL.get(code, STATS)
    alternates = "\n".join(
        f'<link rel="alternate" hreflang="{c}" href="{BASE + p}">' for c, p, _, _ in LANGS
    ) + f'\n<link rel="alternate" hreflang="x-default" href="{BASE}">'
    lang_switch = "".join(
        f'<a href="{(up + p) if (up + p) else "./"}" hreflang="{c}" lang="{c}"'
        + (' aria-current="page"' if c == code else "")
        + f">{c.upper()}</a>"
        for c, p, _, _ in LANGS
    )
    app = {
        "@context": "https://schema.org", "@type": "SoftwareApplication", "name": "NovaBar",
        "description": t["app_description"], "inLanguage": code,
        "applicationCategory": "UtilitiesApplication", "operatingSystem": "Windows 10, Windows 11",
        "softwareVersion": VERSION, "fileSize": "11MB", "downloadUrl": RELEASE, "installUrl": RELEASE,
        "url": url, "image": BASE + "assets/og.png", "screenshot": BASE + "assets/hero.webp",
        "license": "https://opensource.org/licenses/MIT", "isAccessibleForFree": True,
        "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
        "author": {"@type": "Person", "name": "davlatfarruxov", "url": "https://github.com/davlatfarruxov"},
        "codeRepository": REPO, "programmingLanguage": "Rust", "featureList": t["feature_list"],
    }
    faq = {
        "@context": "https://schema.org", "@type": "FAQPage", "inLanguage": code,
        "mainEntity": [{"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in t["faq"]],
    }
    nav_ids = ["features", "widgets", "privacy", "plugins", "faq"]
    kick = dict(zip(nav_ids, t["nav"]))
    nav_items = "\n".join(f'        <li><a href="#{i}">{e(n)}</a></li>' for i, n in zip(nav_ids, t["nav"]))
    f = t["features"]
    all_widgets = [w for c in CATEGORIES for w in t["categories"][c][1]]
    half = len(all_widgets) // 2
    def track(ws, rev=False):
        items = "".join(f"<span>{e(w)}</span>" for w in ws)
        return f'<div class="track{" rev" if rev else ""}">{items}{items}</div>'
    cats = "\n".join(
        f"""        <div class="cat rv">
          <h3>{e(t["categories"][c][0])} <small>{len(t["categories"][c][1])}</small></h3>
          <ul class="tags">{"".join(f"<li>{e(w)}</li>" for w in t["categories"][c][1])}</ul>
        </div>"""
        for c in CATEGORIES
    )
    privacy = "\n".join(f'        <article><h3>{LOCK}{e(h)}</h3><p>{e(p)}</p></article>' for h, p in t["privacy"])
    faq_html = "\n".join(f"        <details><summary>{e(q)}</summary><p>{e(a)}</p></details>" for q, a in t["faq"])
    footer_hrefs = [REPO, REPO + "/releases", REPO + "/blob/main/docs/ACCOUNTS.md", REPO + "/blob/main/docs/PLUGINS.md", REPO + "/issues"]
    footer_links = "\n".join(f'      <a href="{h}">{e(n)}</a>' for h, n in zip(footer_hrefs, t["footer_links"]))
    def tile(cls, viz, h, p):
        return f"""        <article class="tile {cls} rv">
          <div class="viz">{viz}</div>
          <h3>{e(h)}</h3>
          <p>{e(p)}</p>
        </article>"""
    bento = "\n".join([
        tile("s4", f'<div class="bigrow"><div><div class="big">{e(stats[0])}</div><small>{e(t["stats"][0])}</small></div><div><div class="big">{e(stats[1])}</div><small>{e(t["stats"][1])}</small></div></div>', *f[0]),
        tile("s2", '<div class="themes"><div class="mini dark"><span class="orb"></span>15:15 · 2%</div><div class="mini glass"><span class="orb"></span>Acrylic</div><div class="mini light"><span class="orb"></span>15:15 · 2%</div></div>', *f[1]),
        tile("s2", '<div class="screen"><div class="mdock"></div><div class="play"></div></div>', *f[2]),
        tile("s2", '<div class="na"><h4>{e(load_po(code).get("GPU Temperature", ["GPU Temperature"])[0])}</h4><span class="fake">0°C</span><span class="v">n/a</span></div>', *f[3]),
        tile("s2", f'<div class="keys"><div>{KEY}NovaBar:github_token</div><div>{KEY}NovaBar:spotify_oauth</div><div>{KEY}NovaBar:google_client_id</div></div>', *f[4]),
        tile("s3", '<div class="ring"><svg viewBox="0 0 120 120"><defs><linearGradient id="rg"><stop offset="0" stop-color="#8b7bff"/><stop offset="1" stop-color="#42d9f4"/></linearGradient></defs><circle class="bg" cx="60" cy="60" r="54"/><circle class="fg" cx="60" cy="60" r="54"/></svg><b>25:00</b></div>', *t["pomo"]),
        tile("s3", '<div class="np"><div class="cover"></div><div><b>Midnight Drive</b><small>Spotify</small><div class="eq" style="margin-top:10px;height:34px"><i></i><i></i><i></i><i></i><i></i><i></i></div></div></div>', *t["media"]),
    ])
    return f"""<!doctype html>
<!-- Generated by tools/site/build.py — edit that file, not this one. -->
<html lang="{code}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{e(t["title"])}</title>
<meta name="description" content="{e(t["description"])}">
<link rel="canonical" href="{url}">
{alternates}
<meta name="robots" content="index, follow, max-image-preview:large">
<meta name="theme-color" content="#06070d">
<meta name="color-scheme" content="dark">
<link rel="icon" href="{up}favicon.ico" sizes="16x16 32x32 48x48">
<link rel="icon" type="image/png" sizes="512x512" href="{up}assets/icon-512.png">
<link rel="apple-touch-icon" href="{up}assets/apple-touch-icon.png">
<link rel="manifest" href="{up}site.webmanifest">
<link rel="preload" as="font" type="font/woff2" href="{up}assets/fonts/inter-display-700.woff2" crossorigin>
<link rel="preload" as="font" type="font/woff2" href="{up}assets/fonts/inter-400.woff2" crossorigin>
<link rel="stylesheet" href="{up}assets/site.css">

<meta property="og:type" content="website">
<meta property="og:site_name" content="NovaBar">
<meta property="og:title" content="{e(t["og_title"])}">
<meta property="og:description" content="{e(t["og_description"])}">
<meta property="og:url" content="{url}">
<meta property="og:image" content="{BASE}assets/og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="{e(t["og_alt"])}">
<meta property="og:locale" content="{locale}">
{chr(10).join(f'<meta property="og:locale:alternate" content="{l}">' for c, _, l, _ in LANGS if c != code)}
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="{e(t["og_title"])}">
<meta name="twitter:description" content="{e(t["tw_description"])}">
<meta name="twitter:image" content="{BASE}assets/og.png">

<script type="application/ld+json">
{ld_json(app)}
</script>
<script type="application/ld+json">
{ld_json(faq)}
</script>
</head>
<body>
<a class="skip" href="#main">{e(t["skip"])}</a>
<div class="aurora" aria-hidden="true"><i></i><i></i><i></i></div>

<header class="nav">
  <div class="bar">
    <a class="brand" href="{up or './'}" aria-label="{e(t["home"])}"><img src="{up}assets/logo-64.png" alt="" width="26" height="26">NovaBar</a>
    <nav aria-label="{e(t["nav_label"])}">
      <ul>
{nav_items}
      </ul>
    </nav>
    <div class="lang" role="navigation" aria-label="{e(t["lang_label"])}">{lang_switch}</div>
    <a class="btn btn-ghost btn-sm" href="{REPO}">{GITHUB_SVG}GitHub</a>
  </div>
</header>

<main id="main">
  <section class="hero" aria-labelledby="hero-title">
    <div class="wrap">
      <span class="pill"><b>v{VERSION}</b>{e(t["eyebrow"])}</span>
      <h1 id="hero-title">{e(t["h1"])}</h1>
      <p class="lead">{e(t["lead"])}</p>
      <div class="cta">
        <a class="btn btn-primary" href="{RELEASE}">{WINDOWS_SVG}{e(t["download"])}</a>
        <a class="btn btn-ghost" href="#features">{e(t["see"])}</a>
      </div>
      <p class="meta">{e(t["meta"])}</p>
      {demo_dock(t, code)}
    </div>
    <div class="marquee" aria-label="{e(t["marquee_label"])}">
      {track(all_widgets[:half])}
      {track(all_widgets[half:], True)}
    </div>
  </section>

  <section id="features" aria-labelledby="features-title">
    <div class="wrap">
      <div class="center rv">
        <span class="kicker">{e(kick["features"])}</span>
        <h2 id="features-title">{e(t["features_title"])}</h2>
        <p class="sub">{t["features_sub"]}</p>
      </div>
      <div class="bento">
{bento}
      </div>
      <p class="note rv">{e(t["stats_note"])}</p>
    </div>
  </section>

  <section aria-labelledby="compact-title">
    <div class="wrap split">
      <div class="rv">
        <h2 id="compact-title">{e(t["compact_title"])}</h2>
        <p class="sub">{e(t["compact_sub"])}</p>
        <ul class="checks">
{checks(t["compact_checks"])}
        </ul>
      </div>
      <div class="frame rv"><img src="{up}assets/hero.webp" width="1160" height="470" loading="lazy" decoding="async" alt="{e(t["hero_alt"])}"></div>
    </div>
  </section>

  <section id="widgets" aria-labelledby="widgets-title">
    <div class="wrap">
      <div class="rv">
        <span class="kicker">{e(kick["widgets"])}</span>
        <h2 id="widgets-title">{e(t["widgets_title"])}</h2>
        <p class="sub">{e(t["widgets_sub"])}</p>
      </div>
      <div class="cats">
{cats}
      </div>
    </div>
  </section>

  <section aria-labelledby="customize-title">
    <div class="wrap split rev">
      <div class="frame rv"><img src="{up}assets/gallery.webp" width="1400" height="900" loading="lazy" decoding="async" alt="{e(t["gallery_alt"])}"></div>
      <div class="rv">
        <h2 id="customize-title">{e(t["customize_title"])}</h2>
        <p class="sub">{e(t["customize_sub"])}</p>
        <ul class="checks">
{checks(t["customize_checks"])}
        </ul>
      </div>
    </div>
  </section>

  <section id="privacy" aria-labelledby="privacy-title">
    <div class="wrap">
      <div class="rv">
        <span class="kicker">{e(kick["privacy"])}</span>
        <h2 id="privacy-title">{e(t["privacy_title"])}</h2>
        <p class="sub">{e(t["privacy_sub"])}</p>
      </div>
      <div class="plist rv">
{privacy}
      </div>
    </div>
  </section>

  <section id="plugins" aria-labelledby="plugins-title">
    <div class="wrap split">
      <div class="rv">
        <span class="kicker">{e(kick["plugins"])}</span>
        <h2 id="plugins-title">{e(t["plugins_title"])}</h2>
        <p class="sub">{e(t["plugins_sub"])}</p>
        <ul class="checks">
{checks(t["plugins_checks"])}
        </ul>
        <p style="margin-top:28px"><a class="btn btn-ghost btn-sm" href="{REPO}/blob/main/docs/PLUGINS.md">{e(t["plugins_link"])} →</a></p>
      </div>
      <div class="win rv"><div class="tb">src/lib.rs<i><span>—</span><span>☐</span><span>✕</span></i></div>
<pre aria-label="{e(t["code_label"])}"><code>{CODE}</code></pre></div>
    </div>
  </section>

  <section id="faq" aria-labelledby="faq-title">
    <div class="wrap faq">
      <div class="head rv">
        <span class="kicker">{e(kick["faq"])}</span>
        <h2 id="faq-title">{e(t["faq_title"])}</h2>
      </div>
      <div class="rv">
{faq_html}
      </div>
    </div>
  </section>

  <section aria-labelledby="final-title">
    <div class="wrap">
      <div class="final rv">
        <h2 id="final-title">{e(t["final_title"])}</h2>
        <p class="sub">{e(t["final_sub"])}</p>
        <div class="cta">
          <a class="btn btn-primary" href="{RELEASE}">{WINDOWS_SVG}{e(t["final_download"])}</a>
          <a class="btn btn-ghost" href="{REPO}">{GITHUB_SVG}{e(t["star"])}</a>
        </div>
      </div>
    </div>
  </section>
</main>

<footer>
  <div class="wrap">
    <span>{e(t["footer"])}</span>
    <nav aria-label="{e(t["footer_label"])}">
{footer_links}
    </nav>
  </div>
</footer>
<script>window.NB_DATES={json.dumps(demo_dates(code), ensure_ascii=False)};</script>
{SCRIPT}
</body>
</html>
"""


def sitemap():
    links = "".join(
        f'\n    <xhtml:link rel="alternate" hreflang="{c}" href="{BASE + p}"/>' for c, p, _, _ in LANGS
    ) + f'\n    <xhtml:link rel="alternate" hreflang="x-default" href="{BASE}"/>'
    urls = "".join(
        f"""
  <url>
    <loc>{BASE + p}</loc>
    <lastmod>{LASTMOD}</lastmod>{links}
    <image:image><image:loc>{BASE}assets/hero.webp</image:loc></image:image>
    <image:image><image:loc>{BASE}assets/gallery.webp</image:loc></image:image>
  </url>"""
        for _, p, _, _ in LANGS
    )
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"
        xmlns:xhtml="http://www.w3.org/1999/xhtml"
        xmlns:image="http://www.google.com/schemas/sitemap-image/1.1">{urls}
</urlset>
"""


def outputs():
    en = set(TEXT["en"])
    for code, path, locale, _ in LANGS:
        missing = en - set(TEXT[code])
        if missing:
            raise SystemExit(f"{code}: missing keys {sorted(missing)}")
        yield SITE / path / "index.html", page(code, path, locale, TEXT[code])
    yield SITE / "sitemap.xml", sitemap()


def main():
    check = "--check" in sys.argv
    stale = []
    for file, content in outputs():
        if check:
            if not file.exists() or file.read_text(encoding="utf-8") != content:
                stale.append(file.relative_to(ROOT))
        else:
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(content, encoding="utf-8")
            print("wrote", file.relative_to(ROOT))
    if stale:
        raise SystemExit("out of date (run python3 tools/site/build.py): " + ", ".join(map(str, stale)))


if __name__ == "__main__":
    main()
