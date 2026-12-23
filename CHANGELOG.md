# Changelog
Format: Keep a Changelog. Sürümleme: CLAUDE.md > Sürümleme.

## [Unreleased]

## [0.1.2] - 2026-12-23
### Değişti
- Fare taskbar dışında hareket ederken hook kaldırılıyor, imleç 50 ms'de bir yoklanıyor: hook thread'i 1000 Hz farede 32,6 → 1,7 ms/s, 125 Hz'de 5,8 → 1,8 ms/s. Taskbar'a girişten sonraki ilk ~50 ms'de tekerlek yakalanmayabilir (ADR-0002)

## [0.1.1] - 2026-11-22
### Düzeltildi
- %100 dışı ölçekli monitörün taskbar'ında (ör. %125 ikincil) tekerlek çalışmıyordu: Windows LL hook callback'ini DPI-unaware çağırıyor, `WindowFromPoint` fiziksel koordinatta NULL dönüyordu. DPI bağlamı callback içinde kurulup geri alınıyor

## [0.1.0] - 2026-11-22
### Eklendi
- Proje iskeleti
- Çekirdek kütüphane: taskbar üstünde tekerlek → sistem sesi (Windows flyout), `lowvolume.toml` config, tek örnek mutex
- Standalone `lowvolume.exe`: tray menüsü (Etkin, Config'i aç/yeniden yükle, Başlangıçta çalıştır, Çıkış), log
