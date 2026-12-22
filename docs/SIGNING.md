# MimoScan — Güncelleme ve Kod İmzalama Notları

## 1. Tauri Updater (otomatik güncelleme)

### Anahtarlar
- Minisign anahtar çifti bu makinede şu konumda üretildi:
  - Özel anahtar: `%USERPROFILE%\.mimoscan-keys\mimoscan.key` (gizli tutun, repoya eklemeyin)
  - Genel anahtar: `%USERPROFILE%\.mimoscan-keys\mimoscan.key.pub`
- Genel anahtar `src-tauri/tauri.conf.json` içindeki `plugins.updater.pubkey` alanına yazıldı.
- **Özel anahtarı kaybederseniz** yeni sürümler için güncelleme imzalayamazsınız; yedekleyin.

### GitHub Actions secret'ları
Depo → Settings → Secrets and variables → Actions bölümüne ekleyin:
- `TAURI_SIGNING_PRIVATE_KEY`: `mimoscan.key` dosyasının içeriği (veya CI makinesindeki yolu)
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: anahtar üretilirken parola verilmediyse boş bırakın (veya secret'ı hiç eklemeyin)

### Sürüm yayınlama
1. `package.json`, `src-tauri/Cargo.toml` ve `src-tauri/tauri.conf.json` içindeki sürümü artırın (ör. `0.7.0`).
2. Commit edip `v0.7.0` etiketi oluşturun ve push edin:
   ```bash
   git tag v0.7.0
   git push origin v0.7.0
   ```
3. GitHub Actions `release.yml` iş akışı:
   - `npx tauri build` ile NSIS/MSI kurulum dosyaları + `.sig` imzalarını üretir,
   - `latest.json` dosyasını oluşturur,
   - GitHub Release'e tüm dosyaları yükler.
4. Uygulamadaki **Ayarlar → Güncellemeler → Güncellemeleri Kontrol Et** butonu
   `https://github.com/mesutde/MimoScan/releases/latest/download/latest.json` adresini kontrol eder.

### Yerel test için imzalı derleme
```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content "%USERPROFILE%\.mimoscan-keys\mimoscan.key" -Raw
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
npx tauri build
```
`TAURI_SIGNING_PRIVATE_KEY` tanımlı değilse `createUpdaterArtifacts: true` nedeniyle paketleme adımı imza hatası verebilir;
bu durumda sadece exe üretmek için `npx tauri build --no-bundle` kullanın (updater `.sig` üretmez).

## 2. Authenticode Kod İmzalama (SmartScreen)

SmartScreen itibarı için geçerli bir OV/EV kod imzalama sertifikası (veya Azure Trusted Signing) gerekir.
Sertifika olmadan yapılabilecek tek şey altyapıyı hazırlamaktır.

### Sertifika sağlandıktan sonra
1. Sertifikayı `.pfx` olarak dışa aktarın, base64'e çevirip GitHub secret olarak ekleyin:
   `WINDOWS_CERTIFICATE` ve `WINDOWS_CERTIFICATE_PASSWORD`.
2. `release.yml` içinde `npx tauri build` adımından önce sertifikayı `RUNNER_TEMP\cert.pfx` olarak çözün.
3. `src-tauri/tauri.conf.json` → `bundle.windows` altına ekleyin:
   ```json
   "certificateThumbprint": "<SERTİFİKA_PARMAK_İZİ>",
   "digestAlgorithm": "sha256",
   "timestampUrl": "http://timestamp.digicert.com"
   ```
   (Alternatif: CI'da `signtool sign /f cert.pfx /p ... /tr ... /td sha256` ile exe ve kurulum dosyalarını imzalayın.)
4. `signtool verify /pa` ile doğrulama adımı ekleyin.

Not: Sertifika olmadan dağıtılan imzasız exe'ler kullanıcılarda SmartScreen "Bilinmeyen yayıncı" uyarısı göstermeye devam eder.
