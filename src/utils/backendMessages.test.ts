import { describe, expect, it } from "vitest";
import { localizeBackendMessage } from "./backendMessages";

describe("localizeBackendMessage", () => {
  it("keeps Turkish messages unchanged for tr", () => {
    expect(localizeBackendMessage("Hazır", "tr")).toBe("Hazır");
  });

  it("translates common progress messages for en", () => {
    expect(localizeBackendMessage("Hazır", "en")).toBe("Ready");
    expect(
      localizeBackendMessage("Klasör taranıyor: C:\\Users\\Mesut", "en")
    ).toBe("Scanning folder: C:\\Users\\Mesut");
    expect(
      localizeBackendMessage("Metin çıkarılıyor (3/10): rapor.pdf", "en")
    ).toBe("Extracting text (3/10): rapor.pdf");
    expect(
      localizeBackendMessage(
        "Senkronizasyon tamamlandı: 120 tarandı, 15 indekslendi, 5 atlandı, 2 silindi",
        "en"
      )
    ).toBe("Sync complete: 120 scanned, 15 indexed, 5 skipped, 2 removed");
  });

  it("translates skip reasons and leaves unknown messages untouched", () => {
    expect(localizeBackendMessage("Boş dosya (0 B)", "en")).toBe(
      "Empty file (0 B)"
    );
    expect(
      localizeBackendMessage("Hariç tutulan uzantı kuralı (.exe)", "en")
    ).toBe("Excluded extension rule (.exe)");
    expect(localizeBackendMessage("özel bilinmeyen mesaj", "en")).toBe(
      "özel bilinmeyen mesaj"
    );
  });
});
