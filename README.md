<img width="2560" height="1440" alt="image" src="https://github.com/user-attachments/assets/2847a625-9155-4e7b-9224-783704f687d0" />


# MimoScan v0.3.0

**Hızlı, Taşınabilir, Çevrimdışı (Offline) Masaüstü Tam Metin Arama ve Belge Arşivi Motoru**  
**Fast, Portable, Offline Desktop Full-Text Search & Document Archive Engine**

[![Release](https://img.shields.io/badge/version-v0.3.0-blue.svg)](https://github.com/mesutde/MimoScan/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-lightgrey.svg)](https://github.com/mesutde/MimoScan/releases)

> 🇹🇷 **İthaf:** *Bu yazılım, Kamuran Hanım'ın belgelerine ve arşivine kolayca ulaşabilmesi için gönülden gelen bir istek ve faydalı olabilme düşüncesiyle geliştirilmiştir.*  
> *Herkesin ücretsiz kullanımına sunulan bu çalışmanın hayırlı işlere vesile olmasını dileriz. Allah kendisine sağlık, afiyet ve huzur versin. Dualarınızı eksik etmeyin.*
>
> 🇬🇧 **Dedication:** *This software was created with sincere dedication and a wish to be genuinely helpful so Kamuran Hanım can easily reach her documents and archives. Offered free for everyone's benefit — may it serve good causes, and may God grant her health, well-being, and peace.*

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
- **Akıllı & Gelişmiş Arama Operatörleri**:
  - **Birlikte Arama (`---`)**: `mesut---demirci` — aynı belgede her iki ifade de geçiyorsa listeler (VE / AND).
  - **Hariç Tutma (`!!!`)**: `mesut!!!demirci` — belgede iki ifadeden hiçbiri geçmiyorsa listeler (DEĞİL / NOR).
  - **Çift Virgül (`,,`) Çoklu Sorgu**: `mesut,, demirci,, davetname` ayrı sorguları tek listede toplar; tek virgül (`,`) metnin parçası olarak korunur.
  - **Dosya Adı / Yol Modu (`Ad / Yol`) & Ön Ekler**: `name:rehber`, `path:2024` veya tek tık *Ad/Yol* modu.
  - **Boolean, Yakınlık & Regex**: `&` (VE), `|` (VEYA), `!` (DEĞİL), `"tam ifade"`, `NEAR/n` ve düzenli ifade (`Regex`) modu.
- **Zengin Önizleme Ekranı**:
  - **Tam Ekran Resim Görüntüleyici**: Resme **çift tıklayarak** tam ekran açın; tekrar **çift tıklayarak** veya **`ESC`** ile normal görünüme dönün.
  - **Excel / CSV Tablo Görünümü**, **PDF Sayfa Görselleştirme**, **Kod Sözdizimi Renklendirme** ve dosya içi canlı arama (`localSearch`).
- **Tablo / Kart Görünümü, Favoriler, Ayrı Klasörler/Ayarlar & Toplu İşlemler**:
  - Sonuçları **Kart** veya **sütun başlıklarına tıklanarak sıralanabilen Tablo** halinde görüntüleme.
  - Çoklu seçim (`Checkbox`) ile: **Klasöre Kopyala**, **Klasöre Taşı (Aktar)**, **SHA-256 / MD5 CSV Dışa Aktar** ve **Eşleşen Satırları Dışa Aktar**.
- **Yerel (LAN) ve Uzak Web Arayüzü + MCP/JSON-RPC Sunucusu**:
  - Yerleşik HTTP sunucusu üzerinden aynı ağdaki (`http://<LAN-IP>:<port>`) veya tünel (`Cloudflare Tunnel` / `Tailscale` / Port Yönlendirme) aracılığıyla uzak cihazlardan tarayıcı ile arama ve dosya indirme (`GET /`, `/api/search`, `/download`, `/rpc`, `/mcp`), isteğe bağlı PIN/Token korumasıyla.
- **Windows Sistem Tepsisi, Kısayollar & Çift Dil (`TR` / `EN`)**:
  - Pencere çarpı (`X`) ile kapatıldığında sistem tepsisine yerleşir ve bildirim balonu ile *"Buradayım"* uyarısı verir; global kısayol **`Ctrl + Alt + F`** ile her yerden açılır. Tepsi simgesine sağ tıklayıp **Çıkış** ile tamamen kapatılabilir.

### Kurulum ve Kullanım (Türkçe)

1. [Releases](https://github.com/mesutde/MimoScan/releases) sayfasından **`MimoScan_0.3.0_x64-setup.exe`** kurulum dosyasını (veya taşınabilir `mimoscan.exe`'yi) indirin.
2. Kurulumu çalıştırın ve açılan ekranda **Klasör Ekle** butonuyla taranacak klasörleri, **Ayarlar** butonuyla OCR / Büyük Dosya / Web Sunucu ayarlarını yapın.
3. İndeks veritabanı portable olarak uygulama yanındaki `MimoScanIndex/` klasöründe tutulur; dilediğiniz bilgisayara klasörüyle kopyalayabilirsiniz.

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
- **Smart Search Syntax & Bilingual UI (`EN` / `TR`)**:
  - **Co-occurrence (`---`)**: `mesut---demirci` matches documents containing BOTH terms.
  - **Strict Exclusion (`!!!`)**: `mesut!!!demirci` matches documents containing NEITHER term.
  - **Multi-Query (`,,`)**, `name:` / `path:` prefixes, Name/Path Everything mode, boolean (`&`, `|`, `!`), `"phrases"`, `NEAR/n`, and `Regex`.
- **Rich Document Preview**:
  - **Fullscreen Image Viewer**: Double-click an image to enter fullscreen; double-click again or press `ESC` to exit.
  - **Spreadsheet Table Mode** for `.xlsx` / `.csv` / `.tsv`, **PDF Page Image Rendering**, and code syntax highlighting.
- **Table & Card Views, Dedicated Settings Screen, Saved Searches & Bulk Actions**:
  - Clickable column sorting, Saved Searches quick bar, and multi-select bulk actions: **Copy to Folder**, **Move to Folder**, **Export SHA-256 / MD5 Checksums CSV**, and **Export Matching Snippets**.
- **Built-in Local / LAN / Remote Web UI + MCP & JSON-RPC Server**:
  - Share a clean browser search & file download UI (`http://127.0.0.1:<port>` or `0.0.0.0` LAN IP) with optional PIN/Token authentication, plus `/rpc` & `/mcp` endpoints.
- **Windows Tray Integration**:
  - Clicking `X` minimizes to the Windows System Tray with a notification tip; press **`Ctrl + Alt + F`** anytime to bring it back, or right-click the tray icon to quit completely.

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
