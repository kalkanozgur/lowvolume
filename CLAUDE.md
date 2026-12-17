# Proje kuralları — lowvolume

Ortak kurallar `CLAUDE-RULES.md`'de (GitHub'dan indirenler ve diğer ajanlar için; Claude aynı kuralları global `CLAUDE.md`'den alır). Bu dosya yalnız sapmaları ve projeye özel kuralları yazar.
Modül kuralları: @docs/rules/rust.md

> Ortak kurallar: `~/.claude/CLAUDE.md` §2–2a (Claude dışı araçlar da okusun). Bu dosya yalnız sapmaları ve projeye özel kuralları içerir.

## Genel
- Tek doğruluk kaynağı: `docs/spec.md`. Spekten sapan karar → önce ADR, sonra spek güncellemesi.
- Geri dönüşü pahalı kararlar → `docs/decisions/ADR-XXXX-<konu>.md`.

## Rust
- Cargo standardı: kökte `Cargo.toml`, `src/lib.rs` (lowmon-tray de kullanır), `src/main.rs` (standalone bin).
- Bağımlılık sürümleri lowmonitor `[workspace.dependencies]` ile aynı (ör. `windows-sys` 0.61, `serde`, `toml`); yeni bağımlılık ADR ile.
- Yasak: tokio/async runtime, WMI, .NET, WebView, `tray-icon`/`winit`.
- Hook callback'i blok işlem yapmaz (WindowFromPoint + sınıf kontrolü + kanala / kendi thread'ine gönderim dışında iş yok).
- Performans bütçesi: idle CPU %0, çalışma kümesi < 3 MB (standalone). Aşan değişiklik ölçümle gelir.

## Lib API kararlılığı
- `lowmon-tray` bu repoyu `tag` ile git bağımlılığı olarak çeker. Public API değişikliği → MINOR (0.x) bump + lowmonitor tarafında PR.

## Handoff
- Başka bir araçtan (Gemini/OpenCode) gelen çıktıyı uygulamadan önce mevcut kodla ve `docs/spec.md` ile çelişkileri kontrol et.

## Sürümleme
- SemVer, `vMAJOR.MINOR.PATCH` git tag; tag öncesi CHANGELOG güncellenir.

## Commit mesajları
Conventional Commits: `feat(hook): …`, `fix(tray): …`, `docs: …`, `chore: …`
