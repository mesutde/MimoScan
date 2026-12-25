<img width="2560" height="1440" alt="image" src="https://github.com/user-attachments/assets/2847a625-9155-4e7b-9224-783704f687d0" />


# MimoScan v0.9.0

**Hızlı, Taşınabilir, Çevrimdışı (Offline) Masaüstü Tam Metin Arama ve Belge Arşivi Motoru**  
**Fast, Portable, Offline Desktop Full-Text Search & Document Archive Engine**

[![Release](https://img.shields.io/badge/version-v0.9.0-blue.svg)](https://github.com/mesutde/MimoScan/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-lightgrey.svg)](https://github.com/mesutde/MimoScan/releases)

> 🇹🇷 **İthaf:** *Bazen küçük bir katkının, bir başkasının hayatında büyük kolaylıklar sağlayabileceğine inanıyorum.*  
> *Bu düşünceyle, Kamuran Hanım'ın belgelerine ve arşivine daha kolay ulaşabilmesine yardımcı olmak amacıyla bu yazılımı geliştirdim. Tamamen ücretsiz ve [açık kaynaklı](https://github.com/mesutde/MimoScan) olarak herkesin kullanımına sunduğum bu çalışmanın güzel ve hayırlı işlere vesile olmasını temenni ediyorum.*  
> *Allah kendisine sağlık, afiyet, huzur ve hayırlı ömürler nasip etsin. Dualarınızı eksik etmeyin.*
>
> 🇬🇧 **Dedication:** *I believe that sometimes even a small contribution can bring great ease to someone else's life.*  
> *With this thought, I developed this software to help Kamuran Hanım reach her documents and archives more easily. Offered completely free and [open-source](https://github.com/mesutde/MimoScan) for everyone's benefit — may this work serve good and meaningful causes. May God grant her health, well-being, peace, and a blessed life.*

---

[🇹🇷 Türkçe Dokümantasyon](#-türkçe-açıklama) • [🇬🇧 English Documentation](#-english-documentation) • [📦 Kurulum / Download (Releases)](https://github.com/mesutde/MimoScan/releases)

---

## 🇹🇷 Türkçe Açıklama

**MimoScan**, Rust + Tauri v2 + React + SQLite FTS5 altyapısıyla geliştirilmiş, internet bağlantısına ihtiyaç duymadan çalışan yüksek hızlı yerel dosya ve içerik arama uygulamasıdır.

### Öne Çıkan Özellikler

- **SQLite FTS5 (`prefix='2 3'`) + Zstd Sıkıştırma**: Milyonlarca satırı milisaniyeler içinde arar; tam metin indekslerini Zstd ile sıkıştırarak diskte minimum yer kaplar.
- **Büyük Dosya Akış Motoru (≤500 MB varsayılan, 4096 MB'a kadar)**: Yüzlerce megabaytlık `.txt`, `.log`, `.csv`, `.json` dosyalarını arayüzü dondurmadan indeksler ve satır penceresiyle anında önizler.
- **Geniş Belge & Arşiv Desteği**:
  - **UYAP Doküman Formatı (`.udf`)**: ZIP/XML içerikli e-imzalı/şablon UYAP `.udf` belgelerini doğrudan okur ve indeksler.
  - **Office & PDF**: `.pdf` (taranmış PDF'lerde OCR desteği ile), `.doc`, `.docx`, `.xls`, `.xlsx`, `.ppt`, `.pptx`, `.odt`, `.ods`, `.odp`, `.rtf`, `.wps`, `.et`, `.dps`, `.one`, `.ofd`.
  - **Arşivler (Diske Çıkarmadan Bellek İçi Tarama)**: `.zip`, `.7z`, `.tar`, `.gz`, `.tgz`, `.rar`.
  - **e-Posta, eKitap, Zihin Haritası & Kod**: `.eml`, `.epub`, `.mobi`, `.azw3`, `.chm`, `.djvu`, `.xmind`, `.mm`, `.mmap`, `.emmx`, `.eddx`, `.ziw` ve tüm kaynak kod/veri uzantıları.
- **Akıllı Türkçe Karakter Desteği**: `UTF-8`, `Windows-1254 (ISO-8859-9)`, BOM'suz `UTF-16` ve hatalı kodlanmış Türkçe metinleri (`mojibake`, HTML entity'leri, `.eml` RFC-2047 başlıkları, eski `.doc`/`.xls`) düzgün okuyarak arama dizinine alır.
- **Çevrimdışı (Offline) OCR Motoru**: Windows Yerel OCR (`Windows.Media.Ocr`) ve Tesseract entegrasyonu ile resimlerden, taranmış PDF'lerden ve Office dosyalarının içindeki görsellerden metin çıkarır. Başka bir bilgisayara taşındığında internetsiz anında çalışır.
- **Akıllı & Gelişmiş Arama Operatörleri ve Eşleşme Modları**:
  - **Tam Önce / Sadece Tam / Ön-ek Arama Modları**: `mesut demirci` aramasında önce tam eşleşenleri (ve Excel/CSV yan yana hücrelerde `mesut demirci` veya `demirci mesut` şeklinde geçenleri) üstte, ön-ek/benzer (`DEMİRCİOĞLU`) kayıtları isteğe bağlı altta ya da tamamen gizleyerek listeler.
  - **Birlikte Arama (`---`)**: `mesut---demirci` — aynı belgede her iki ifade de geçiyorsa listeler (VE / AND).
  - **Hariç Tutma (`!!!`)**: `mesut!!!demirci` — belgede iki ifadeden hiçbiri geçmiyorsa listeler (DEĞİL / NOR).
  - **Çift Virgül (`,,`) Çoklu Sorgu**: `mesut,, demirci,, davetname` ayrı sorguları tek listede toplar; tek virgül (`,`) metnin parçası olarak korunur.
  - **Akıllı Kısayol Aramaları (`@tc`, `@tel`, `@mail`, `@iban`, `@vkn`, ...)**: Arama çubuğundaki büyüteç ikonuna tıklayarak T.C. Kimlik algoritmalı doğrulama (`@tc`), telefon (`@tel`: `5xx` / `05xx` / `+90`), e-posta (`@mail`), TR IBAN Mod-97 (`@iban`), Vergi No (`@vkn`), tarih, tutar, URL, plaka ve IP aramalarını tek tıkla başlatın.
  - **Dosya Adı / Yol Modu (`Ad / Yol`) & Ön Ekler**: `name:rehber`, `path:2024` veya tek tık *Ad/Yol* modu.
  - **Boolean, Yakınlık & Regex**: `&` (VE), `|` (VEYA), `!` (DEĞİL), `"tam ifade"`, `NEAR/n` ve düzenli ifade (`Regex`) modu.
- **Zengin Önizleme Ekranı & Tarih Görünümü**:
  - Sonuç listesinde **Son Güncelleme** ve **Oluşturma Tarihi** belirgin rozetler hâlinde birlikte gösterilir.
  - **Tam Ekran Resim Görüntüleyici**: Resme **çift tıklayarak** tam ekran açın; tekrar **çift tıklayarak** veya **`ESC`** ile normal görünüme dönün.
  - **Excel / CSV Tablo Görünümü**, **PDF Sayfa Görselleştirme**, **Kod Sözdizimi Renklendirme** ve dosya içi canlı arama (`localSearch`).
- **Tablo / Kart Görünümü, Kalıcı Çoklu Seçim & Yerleşik PDF / LLM Markdown Birleştirici**:
  - Arama değiştikçe korunan **kalıcı Checkbox seçimi**, **Listeyi Düzenle / Birleştir** penceresi, sürükle-bırak sıra değiştirme.
  - **Yerleşik TrueType PDF Motoru**: Excel/CSV dosyalarını kurumsal stillendirilmiş zebra tablolar hâlinde PDF'e aktarır; okunabilir mevcut `.pdf` dosyalarını **orijinal sayfaları bozulmadan** birleştirir; okunamayan taranmış `.pdf` dosyalarını otomatik **OCR**'dan geçirip aranabilir olarak ekler. Ayrıca LLM analizine hazır temiz Markdown (`.md`) üretir.
  - Toplu işlemler: **Klasöre Kopyala**, **Klasöre Taşı (Aktar)**, **SHA-256 / MD5 CSV Dışa Aktar** ve **Eşleşen Satırları Dışa Aktar**.
- **Anlık Akış (Streaming) Senkronizasyonu**:
  - İndekslenen dosyalar küçük gruplar hâlinde anında WAL veritabanına işlenir; işlem yarıda kesilse bile tamamlanan dosyalar bir daha baştan taranmaz.
- **Yerel (LAN) ve Uzak Web Arayüzü + MCP/JSON-RPC Sunucusu**:
  - Yerleşik HTTP sunucusu üzerinden aynı ağdaki (`http://<LAN-IP>:<port>`) veya tünel (`Cloudflare Tunnel` / `Tailscale` / Port Yönlendirme) aracılığıyla uzak cihazlardan tarayıcı ile arama ve dosya indirme (`GET /`, `/api/search`, `/download`, `/rpc`, `/mcp`), isteğe bağlı PIN/Token korumasıyla.
- **Çoklu Arama Index'leri (İş / Okul / Ev / Geçici) & Tüm Index'lerde Arama**:
  - Sağ üstteki index menüsünden her biri kendi klasör listesine ve arama veritabanına sahip ayrı index'ler oluşturulur (örn. İş, Okul, Ev veya arkadaşınızın getirdiği dosyalar için geçici bir index); arama yalnızca seçili index'te ya da **Tüm indexler** kapsamında birlikte yapılır.
  - **Tüm indexler** kapsamında sonuçlar geldikleri index'in rozetiyle gösterilir; önizleme ve dosya işlemleri tüm index'ler için çalışır.
  - Aktif index'in yanındaki çöp kutusu düğmesiyle index tek onayla silinir; yalnızca o index'e ait arama veritabanı silinir, **orijinal dosyalara ve klasörlere dokunulmaz**. OCR, web sunucu, dil gibi uygulama ayarları tüm index'lerde ortaktır.
- **Windows Sistem Tepsisi, Sessiz Tam Ekran Odaklama & Çift Dil (`TR` / `EN`)**:
  - Uygulama zaten açıkken tekrar başlatılırsa uyarı çıkarmadan mevcut pencereyi tam ekran öne getirir; çarpı (`X`) ile kapatıldığında sistem tepsisine yerleşir.

### Yenilikler (v0.9.0)

- **Çoklu Arama Index'leri:** Sağ üstteki index menüsünden İş, Okul, Ev veya geçici bir index oluşturup her birine ayrı klasörler ekleyin; aramalar seçili index içinde yapılır.
- **Tüm Indexlerde Arama:** Menüden **Tüm indexler** seçilerek tüm index'lerde birlikte arama yapılır; sonuçlarda kaynağın index rozeti görünür ve önizleme çalışır.
- **Tek Onayla Index Silme:** Aktif index'in yanındaki çöp kutusu düğmesi yalnızca o index'in arama veritabanını siler; orijinal dosyalarınıza dokunulmaz.
- **Taşınabilir Veri:** Mevcut `mimoscan.db` otomatik olarak **Genel** index'ine taşınır; her index `MimoScanIndex/indexes/<index-id>/index.db` altında saklanır.

### Kurulum ve Kullanım (Türkçe)

1. [Releases](https://github.com/mesutde/MimoScan/releases) sayfasından **`MimoScan_0.9.0_x64-setup.exe`** kurulum dosyasını (veya taşınabilir `mimoscan.exe`'yi) indirin.
2. Kurulumu çalıştırın ve açılan ekranda **Klasör Ekle** butonuyla taranacak klasörleri, **Ayarlar** butonuyla OCR / Büyük Dosya / Web Sunucu ayarlarını yapın.
3. İndeks veritabanı portable olarak uygulama yanındaki `MimoScanIndex/` klasöründe tutulur; dilediğiniz bilgisayara klasörüyle kopyalayabilirsiniz.

> **Tamamen Çevrimdışı Kurulum:** `0.7.0` kurulum paketi **WebView2 Offline Installer** içerir. Kurulum ve uygulamanın tüm temel özellikleri (indeksleme, arama, OCR, PDF, arşivler, önizleme) internet bağlantısı olmadan çalışır. Yalnızca isteğe bağlı *Güncellemeleri Kontrol Et* ve Web/MCP sunucusunu uzaktan kullanma özellikleri ağ gerektirir.

### Ek Özellikler (v0.7.0)

- **Arama Davranışı:** Arama yalnızca **Enter** tuşuna veya **Ara** butonuna basıldığında başlatılır; yazarken otomatik arama yapılmaz. Öneri, kayıtlı arama, geçmiş veya akıllı `@` kısayolu seçimi açık bir seçim olduğunda hemen arar.
- **İndeks Bakımı:** Klasörler → **Bakım / Yedek** penceresinden bütünlük kontrolü, FTS5 optimize + VACUUM, güvenli yedek alma, yedekten geri yükleme (otomatik güvenlik yedeğiyle), indeksi yeniden oluşturma ve **Taranacakların Önizlemesi** (dry-run: yeni / değişmiş / silinmiş / atlanacak dosyalar).
- **Hariç Tutma Profilleri:** Özel, Sistem Klasörlerini Atla ve Sadece Belgeler profilleri + canlı kural testi.
- **OCR Ayarları:** OCR dili, taranmış PDF sayfa limiti, PDF öncelikli OCR kuyruğu ve taranmış PDF'lerde OCR'ı atlama seçeneği.
- **Arama Deneyimi:** Sonuç listesi içinde filtreleme (`Ctrl+Shift+F`), arama önerileri/otomatik tamamlama (geçmiş, kayıtlı aramalar, akıllı `@` kısayolları, dosya adları) ve iptal edilebilir ilerlemeli arama.
- **MCP Streamable HTTP:** `POST /mcp`, `DELETE /mcp` ve `Mcp-Session-Id` oturumları; sürüm müzakeresi (`2025-06-18`, `2025-03-26`, `2024-11-05`); `mimoscan.*` araç adları (eski adlar uyumluluk için korunur).
- **Erişilebilirlik & Tema:** Modal odak tuzağı/Esc, ARIA etiketleri, azaltılmış hareket desteği, koyu/açık tema değişkenleri ve dile duyarlı sistem tepsisi menüsü.
- **Veritabanı yapısı:** Her index `MimoScanIndex/indexes/<index-id>/index.db` altında ayrı tutulur; mevcut `MimoScanIndex/mimoscan.db` ilk açılışta otomatik olarak **Genel** index'ine taşınır (eski `anytext.db` de otomatik taşınır).
- **Otomatik Güncelleme:** Tauri Updater altyapısı ve imzalı release workflow'u eklendi; uygulama içinden güncelleme kontrolü, indirme ilerlemesi ve yeniden başlatma. İmza anahtarları ve Authenticode sertifikası için bkz. [`docs/SIGNING.md`](docs/SIGNING.md).
- **Dağıtım:** Kurulum dosyası tamamen çevrimdışı kurulum için WebView2 offline installer paketler; GitHub Releases üzerinden yayınlanır.

---

## 🇬🇧 English Documentation

**MimoScan** is a fast, portable, fully offline Windows desktop full-text search & document archiving engine built with **Rust**, **Tauri v2**, **React**, and **SQLite FTS5**.

### Key Features

- **SQLite FTS5 (`prefix='2 3'`) + Zstd Compression**: Sub-second full-text search across large archives with Zstd-compressed raw document storage.
- **Large File Streaming Engine (≤500 MB default, up to 4096 MB)**: Indexes massive `.txt`, `.log`, `.csv`, and `.json` files smoothly using low-memory Zstd line streaming and windowed previews.
- **Wide Format Support**:
  - **UYAP Document Format (`.udf`)**: Native ZIP/XML parser for Turkish judicial/e-signed `.udf` documents.
  - **Office & PDF**: `.pdf` (including scanned PDFs via OCR), `.doc`, `.docx`, `.xls`, `.xlsx`, `.ppt`, `.pptx`, `.odt`, `.ods`, `.odp`, `.rtf`, `.wps`, `.et`, `.dps`, `.one`, `.ofd`.
  - **In-Memory Archive Search**: `.zip`, `.7z`, `.tar`, `.gz`, `.tgz`, `.rar` without extracting to disk.
  - **Emails, eBooks, Mind Maps & Source Code**: `.eml`, `.epub`, `.mobi`, `.azw3`, `.chm`, `.djvu`, `.xmind`, `.mm`, `.mmap`, `.emmx`, `.eddx`, `.ziw`, plus 50+ code & data formats.
- **Smart Search Syntax, Match Modes & Bilingual UI (`EN` / `TR`)**:
  - **Exact-First / Exact-Only / Prefix Modes**: Prioritizes exact matches & order-insensitive adjacent spreadsheet/CSV cell pairs (`mesut demirci` / `demirci mesut`) above optional prefix matches.
  - **Smart Quick Pattern Search (`@tc`, `@tel`, `@mail`, `@iban`, `@vkn`, ...)**: Click the search icon dropdown to run checksum-validated Turkish ID (`@tc`), phone (`@tel`), email (`@mail`), TR IBAN Mod-97 (`@iban`), Tax ID (`@vkn`), dates, amounts, URLs, plates, and IPv4 searches.
  - **Co-occurrence (`---`)**, **Strict Exclusion (`!!!`)**, **Multi-Query (`,,`)**, `name:` / `path:` prefixes, Name/Path Everything mode, boolean (`&`, `|`, `!`), `"phrases"`, `NEAR/n`, and `Regex`.
- **Rich Document Preview & Creation/Modified Timestamps**:
  - Both **Last Modified** and **Creation Date** display clearly in Card and Table result views.
  - **Fullscreen Image Viewer**: Double-click an image to enter fullscreen; double-click again or press `ESC` to exit.
  - **Spreadsheet Table Mode** for `.xlsx` / `.csv` / `.tsv`, **PDF Page Image Rendering**, and code syntax highlighting.
- **Persistent Selection, Native TrueType PDF Merger & LLM Markdown Builder**:
  - Checkbox selections persist across searches; drop external files and drag-sort inside **Merge (MD/PDF)**.
  - **Zero-Browser Native PDF Engine**: Renders `.xlsx`/`.csv` spreadsheets as styled striped PDF tables, preserves readable original `.pdf` pages verbatim when merging, and automatically runs OCR on scanned unreadable `.pdf` documents.
- **Streaming Incremental Sync & Built-in Local/LAN Web + MCP Server**:
  - Indexed batches flush immediately to SQLite WAL so interrupted scans resume without re-indexing completed files. Share a browser UI + `/rpc` / `/mcp` endpoints over LAN or tunnels.
- **Multiple Search Indexes (Work / School / Home / Temp) & Cross-Index Search**:
  - Create separate named indexes from the top-right index menu, each with its own folder list and search database; search only the selected index or switch to **All indexes** to search across every index together.
  - Results in **All indexes** mode carry a source-index badge, and previews and file actions work across indexes.
  - The trash button next to the active index deletes it after a single confirmation; only its search database is removed and **your original files and folders are never touched**. App settings (OCR, web server, language) are shared by all indexes.
- **Windows Tray Integration**:
  - Clicking `X` minimizes to the Windows System Tray with a notification tip; press **`Ctrl + Alt + F`** anytime to bring it back, or right-click the tray icon to quit completely.

### What's New in v0.9.0

- **Multiple Search Indexes:** Create named indexes (Work, School, Home, Temporary, ...) from the top-right index menu, each with its own folder list and search database.
- **Cross-Index Search:** Switch to **All indexes** to search every index together; results carry a source-index badge and previews work across indexes.
- **One-Click Index Deletion:** The trash button next to the active index deletes only that index's search database after a single confirmation; original files are never touched.
- **Portable Storage:** Each index lives in `MimoScanIndex/indexes/<index-id>/index.db`; an existing `mimoscan.db` is migrated automatically into the **Genel** index.

### What's New in v0.8.0

- **Fully Offline Installer:** The Windows setup embeds the WebView2 Offline Installer, so installation and all core features (indexing, search, OCR, PDF, archives, preview) work without an internet connection. Only the optional update check and remote Web/MCP access require a network.
- **Encrypted PDF Support:** AES-256 PDFs (R5/R6) that open without a user password (permission/owner-protected) are transparently decrypted and their text layer is indexed. PDFs requiring an open password are clearly skipped with a "password required" reason.
- **Explicit Search:** Searches run only when you press **Enter** or click the **Search** button; typing no longer triggers automatic searches.
- **Index Maintenance:** Integrity check, FTS5 optimize + VACUUM, safe backup, restore from backup (with automatic safety backup), rebuild index, and a scan preview / dry-run.
- **Exclusion Profiles & Live Rule Tester:** Custom, Skip System Folders, and Documents Only profiles with instant path testing.
- **OCR Settings:** OCR language, scanned PDF page limit, priority OCR queue for PDFs, and skip-OCR-for-scanned-PDFs option.
- **Search Experience:** In-result filtering (`Ctrl+Shift+F`), search suggestions/autocomplete, and cancellable progress for regex searches.
- **MCP Streamable HTTP:** Session-based `/mcp` endpoint (`POST`/`DELETE`), protocol version negotiation, and consistent `mimoscan.*` tool names (legacy aliases kept).
- **Accessibility, Theme & Tray:** Modal focus trap/Esc handling, ARIA labels, reduced-motion support, theme variables, and localized tray menu/notifications.
- **Auto Update:** Tauri Updater integration with signed release artifacts and in-app update checks. See [`docs/SIGNING.md`](docs/SIGNING.md).
- **Database:** Each index lives in `MimoScanIndex/indexes/<index-id>/index.db`; an existing `MimoScanIndex/mimoscan.db` is migrated automatically into the first **Genel** index (legacy `anytext.db` is migrated as well).

---

## 🛠️ Kaynak Koddan Derleme / Building From Source

```bash
npm install
npm run tauri dev
cargo test --manifest-path src-tauri/Cargo.toml --workspace
npm run tauri build
```

---

## 📄 Lisans / License

Bu proje [MIT Lisansı](LICENSE) altında ücretsiz ve açık kaynaklı olarak sunulmaktadır.
