# ADR-0002: Hook yalnız gerektiğinde kurulu
- Tarih: 2026-12-22
- Durum: Kabul

## Bağlam
`WH_MOUSE_LL` her fare olayında hook thread'ini uyandırır; callback hemen dönse bile olay başına ~33–46 µs. Ölçüm (`QueryThreadCycleTime`, sentetik ±1 px hareket): hareketsiz ~0, 125 Hz 5,8 ms/s, 1000 Hz 32,6 ms/s.

## Karar
- Fare duruyorken veya imleç taskbar üstündeyken hook kurulu.
- Taskbar dışında olay gelince hook kalkar, imleç 50 ms'de bir yoklanır; taskbar'a girince veya imleç ~1 sn durunca hook geri kurulur, yoklama durur (boşta 0 uyanma).
- Taskbar üstünde harekette sorgu en çok 50 ms'de bir; tekerlek olayında her zaman.

## Seçenekler
| Seçenek | Neden değil |
|---|---|
| Sürekli yoklama | Boşta da uyanma; "idle %0" bütçesini bozar |
| Yoklama 100 ms | ~0,8 ms/s daha az, ama tekerleğin kaçabileceği süre iki katı |
| Raw Input | Her harekette yine uyandırır, olayı yutamaz |

## Sonuçlar
| Durum | Önce ms/s | Sonra ms/s |
|---|---|---|
| Hareketsiz | 0,00–0,03 | 0,00 |
| 125 Hz hareket | 5,8 | 1,8 |
| 1000 Hz hareket | 32,6 | 1,7 |
| Taskbar üstünde 125 Hz | 5,5 | 6,2–7,0 |

- Eksi: imleç hareket hâlinde taskbar'a girdikten sonraki ilk ~50 ms'de tekerlek yakalanmayabilir (10 denemede: 0 ms 1, 20 ms 3, 50 ms ve sonrası 10). Kaçan çentik gecikmez, alttaki pencereye gider. Yakalanan olayın gecikmesi aynı (~0,3 ms).
- Eksi: hareket hızı ~45 olay/sn altındayken yoklama olaydan pahalıya gelebilir (hesap; ölçülmedi).
