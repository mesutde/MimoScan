# MimoScan v0.2.0

**Hızlı, Taşınabilir, Çevrimdışı (Offline) Masaüstü Tam Metin Arama ve Belge Arşivi Motoru**  
**Fast, Portable, Offline Desktop Full-Text Search & Document Archive Engine**

[![Release](https://img.shields.io/badge/version-v0.2.0-blue.svg)](https://github.com/mesutde/MimoScan/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-lightgrey.svg)](https://github.com/mesutde/MimoScan/releases)

> 🇹🇷 **İthaf:** *Bu yazılım, Kamuran Hanım'ın belgelerine ve arşivine kolayca ulaşabilmesi için iyi niyetle ve sevgiyle geliştirilmiştir. Herkesin ücretsiz kullanımına sunulan bu çalışmanın hayırlı işlere vesile olmasını dileriz. Allah kendisine sağlık, afiyet ve huzur versin. Dualarınızı eksik etmeyin.*
>
> 🇬🇧 **Dedication:** *This software was developed with goodwill and love so that Kamuran Hanım can easily access her documents and archives. Offered free for everyone's benefit — wishing her health, well-being, and peace.*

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
- **Çevrimdışı (Offline) OCR Motoru**: Windows Yerel OCR (`Windows.Media.Ocr`) ve Tesseract entegrasyonu ile resimlerden (`.png`, `.jpg`, `.bmp`, `.tif`, `.webp`), taranmış PDF'lerden ve Office dosyalarının içindeki görsellerden metin çıkarır. Başka bir bilgisayara taşındığında internetsiz anında çalışır.
- **Akıllı & Gelişmiş Arama Operatörleri**:
  - **Türkçe Karakter Uyumu**: `i/İ/ı`, `ş/s`, `ğ/g`, `ü/u`, `ö/o`, `ç/c` duyarsız arama ve vurgulama.
  - **Çift Virgül (`,,`) Çoklu Sorgu**: `mesut,, demirci,, davetname` ayrı sorguları tek listede toplar; tek virgül (`,`) metnin parçası olarak korunur.
  - **Dosya Adı / Yol Modu (`Ad / Yol`) & Ön Ekler**: `name:rehber`, `path:2024` veya tek tık *Ad/Yol* modu.
  - **Boolean, Yakınlık & Regex**: `&` (VE), `|` (VEYA), `!` (DEĞİL), `"tam ifade"`, `NEAR/n` ve düzenli ifade (`Regex`) modu.
  - **Kapsamlı Akıllı Arama**: Tam eşleşme çıkmazsa otomatik ön-ek (`kelime*`) + camelCase/dosya adı eşleştirme.
- **Zengin Önizleme Ekranı**:
  - **Tam Ekran Resim Görüntüleyici**: Resme **çift tıklayarak** tam ekran açın; tekrar **çift tıklayarak** veya **`ESC`** ile normal görünüme dönün.
  - **Excel / CSV Tablo Görünümü**: Sayfa ve sütunları düzenli tablo olarak görüntüleme.
  - **PDF Sayfa Görselleştirme**: PDF sayfalarını uygulama içinden görsel olarak gezme.
  - **Kod Sözdizimi Renklendirme** ve dosya içi canlı arama (`localSearch`).
- **Tablo / Kart Görünümü, Favoriler ve Toplu İşlemler**:
  - Sonuçları **Kart** veya **sütun başlıklarına tıklanarak sıralanabilen Tablo** halinde görüntüleme.
  - Çoklu seçim (`Checkbox`) ile: **Klasöre Kopyala**, **Klasöre Taşı (Aktar)**, **SHA-256 / MD5 CSV Dışa Aktar** ve **Eşleşen Satırları Dışa Aktar**.
  - Sık kullanılan aramaları tek tıkla çağırmak için **Favori Aramalar**.
- **Yerel (LAN) ve Uzak Web Arayüzü + MCP/JSON-RPC Sunucusu**:
  - Yerleşik HTTP sunucusu üzerinden aynı ağdaki (`http://<LAN-IP>:<port>`) veya tünel (`Cloudflare Tunnel` / `Tailscale` / Port Yönlendirme) aracılığıyla uzak cihazlardan tarayıcı ile arama ve dosya indirme (`GET /`, `/api/search`, `/download`, `/rpc`, `/mcp`), isteğe bağlı PIN/Token korumasıyla.
- **Windows Entegrasyonu & Çift Dil (`TR` / `EN`)**:
  - Global kısayol **`Ctrl + Alt + F`** ile uygulamayı her yerden öne getirme, Sistem Tepsisi (Tray) kontrolü, Windows başlangıcında arka planda başlatma, zamanlanmış otomatik tarama (`interval` / `daily`) ve tek tıkla masaüstü kısayolu oluşturma.

### Kurulum ve Kullanım (Türkçe)

1. [Releases](https://github.com/mesutde/MimoScan/releases) sayfasından **`MimoScan_0.2.0_x64-setup.exe`** kurulum dosyasını (veya taşınabilir `mimoscan.exe`'yi) indirin.
2. Kurulumu çalıştırın ve açılan ekranda **Klasör Ekle** butonuyla taranacak klasörleri seçin.
3. İndeks veritabanı portable olarak uygulama yanındaki `MimoScanIndex/` klasöründe tutulur; dilediğiniz bilgisayara klasörüyle kopyalayabilirsiniz.

---

## 🇬🇧 English Documentation

**MimoScan** is a fast, portable, fully offline Windows desktop full-text search & document archiving engine built with **Rust**, **Tauri v2**, **React**, and **SQLite FTS5**.

### Key Features

- **SQLite FTS5 (`prefix='2 3'`) + Zstd Compression**: Sub-second full-text search across large archives with Zstd-compressed raw document storage.
- **Large File Streaming Engine (≤500 MB default, up to 4096 MB)**: Indexes massive `.txt`, `.log`, `.csv`, and `.json` files smoothly using low-memory Zstd line streaming (`get_text_window` windowed preview avoids UI freezes).
- **Wide Format Support**:
  - **UYAP Document Format (`.udf`)**: Native ZIP/XML parser for Turkish judicial/e-signed `.udf` documents.
  - **Office & PDF**: `.pdf` (including scanned PDFs via OCR), `.doc`, `.docx`, `.xls`, `.xlsx`, `.ppt`, `.pptx`, `.odt`, `.ods`, `.odp`, `.rtf`, `.wps`, `.et`, `.dps`, `.one`, `.ofd`.
  - **In-Memory Archive Search**: `.zip`, `.7z`, `.tar`, `.gz`, `.tgz`, `.rar` without extracting to disk.
  - **Emails, eBooks, Mind Maps & Source Code**: `.eml`, `.epub`, `.mobi`, `.azw3`, `.chm`, `.djvu`, `.xmind`, `.mm`, `.mmap`, `.emmx`, `.eddx`, `.ziw`, plus 50+ code & data formats.
- **Offline OCR**: Supports Windows built-in OCR (`Windows.Media.Ocr`) and local Tesseract for images, scanned PDFs, and images embedded inside DOCX/XLSX/PPTX files.
- **Smart Search Syntax & Bilingual UI (`EN` / `TR`)**:
  - Turkish character folding (`İ/ı/i`, `ş/s`, `ğ/g`, `ü/u`, `ö/o`, `ç/c`).
  - Double-comma (`,,`) independent OR queries, `name:` / `path:` prefixes, Name/Path Everything mode, boolean (`&`, `|`, `!`), `"phrases"`, `NEAR/n`, `Regex`, and comprehensive prefix fallback.
- **Rich Document Preview**:
  - **Fullscreen Image Viewer**: Double-click an image to enter fullscreen; double-click again or press `ESC` to exit.
  - **Spreadsheet Table Mode** for `.xlsx` / `.csv` / `.tsv`, **PDF Page Image Rendering**, and lightweight code syntax highlighting.
- **Table & Card Views, Saved Searches & Bulk Actions**:
  - Clickable column sorting, Saved Searches quick bar, and multi-select bulk actions: **Copy to Folder**, **Move to Folder**, **Export SHA-256 / MD5 Checksums CSV**, and **Export Matching Snippets**.
- **Built-in Local / LAN / Remote Web UI + MCP & JSON-RPC Server**:
  - Share a clean browser search & file download UI (`http://127.0.0.1:<port>` or `0.0.0.0` LAN IP) with optional PIN/Token authentication, plus `/rpc` & `/mcp` endpoints for AI/automation clients.
- **Windows Integration**:
  - Global hotkey **`Ctrl + Alt + F`**, System Tray menu, scheduled background sync (`interval` or `daily`), launch at Windows startup (`--minimized`), and 1-click Desktop Shortcut creation.

---

## 🛠️ Kaynak Koddan Derleme / Building From Source

### Gereksinimler / Prerequisites
- **Node.js** 18+
- **Rust** (`rustup` / `cargo` stable MSVC toolchain on Windows)
- **WebView2 Runtime** (pre-installed on Windows 10/11)

### Adımlar / Steps

```bash
# Bağımlılıkları yükleyin / Install frontend dependencies
npm install

# Geliştirme modunda çalıştırın / Run in development mode
npm run tauri dev

# Testleri çalıştırın / Run Rust backend unit tests
cargo test --manifest-path src-tauri/Cargo.toml --workspace

# Release .exe ve Windows NSIS yükleyicisi üretin / Build release binary & NSIS installer
npm run tauri build
```

Üretilen dosyalar / Build outputs:
- Portable executable: `src-tauri/target/release/mimoscan.exe`
- Windows Setup installer: `src-tauri/target/release/bundle/nsis/MimoScan_0.2.0_x64-setup.exe`

---

## 📄 Lisans / License

Bu proje [MIT Lisansı](LICENSE) altında ücretsiz ve açık kaynaklı olarak sunulmaktadır.
