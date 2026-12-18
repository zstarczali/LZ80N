# zxnDDMA (blitter): háttér, teendők, Windows-os teszt

Készült: 2026-12-18. Egy felhasználó levelének (`blit_image` rutin,
`~/Downloads/blitimage_example`) nyomán.

## 1. Háttér

- A **zxnDDMA** (DMA+, a Next blittere) a **3.03-as core** része
  (System/Next 26.11a). Hivatalos leírás: a 26.11a SD-kártyán
  `/docs/zxnDDMA/zxnddma.gde`, 11 példaprogrammal (`/docs/zxnDDMA/examples`).
  A JNext kártyájáról kimásolható:
  `jnext --sdcard-file-extract /docs`
- Tudása: teljes 22 bites fizikai címek (`$D7` forrás, `$DB` cél),
  téglalapok (`$E3` sorhossz, `$E7` sorok száma, `$EB`/`$EF` sortávolság),
  átlátszó szín (`$F3`), kitöltés (`$F7`), Layer 2 X,Y cél (`$DF` bit 4,
  bit 5 = NR `$13` rejtett puffer). Mód: `$DF` (bit 0 fizikai, 1 2D,
  2 átlátszó, 3 kitöltés, 4 XY, 5 rejtett képernyő).
- A leírás mérése szerint: egy átlátszó 16×16-os labda zxnDDMA-val **7,4-szer
  gyorsabb**, mint a CPU bájtonként, és egy átvitel elég rá.
- Csak a `$6B` porton működik. 3.02-es core-on a parancsbájt elveszik, a
  paraméterei viszont sima regiszterírásnak számítanak, ezért **előbb meg kell
  nézni, van-e zxnDDMA** (a `zxnddma_compare.asm` biztonságos próbája, vagy
  a core verziója: NR `$01` ≥ `$33`).
- **Emulátorok:**
  - JNext 1.4.26 / 1.5.0: még nem tudja (3.02.03). Fejlesztés alatt:
    [jnext #629](https://github.com/jorgegv/jnext/issues/629), kapcsoló
    `--experimental-core-30303`. Ezért rajzolt nálunk a rutinja csak egy
    sárga vonalat.
  - **CSpect 4.5.1.0** (<https://mdf200.itch.io/cspect>, Downloads,
    `CSpect4_5_1_0.zip`): a levélíró szerint benne van a 3.03-as firmware.

## 2. Ami már kész (nincs commitolva, `development` ág)

- `draw_image(img, x, y [, flip])`, `draw_image_part(..., [flip])`,
  `FLIP_X` = 1, `FLIP_Y` = 2. Minden Layer 2 módban, a Nexen futó
  fordítóban is.
- Az átlátszó képeket `LDIRX` másolja a bájtonkénti ciklus helyett:
  kb. 3-szor gyorsabb (az ő jelenete JNextben 5 → 13 FPS). Vízszintes
  tükrözés: `LDDRX`.
- Tesztek (173 + a példákat bejáró self-host tesztek) átmentek.
- Új példa: `examples/flip.lz80n`. Frissült: kézikönyvek + PDF, `spec.md`,
  README, CHANGELOG (Unreleased), VS Code leírások.

## 3. Holnapi teszt Windows alatt (CSpect)

Ebben a mappában (`zxnddma-test/`):

| Fájl | Mi ez | Mit várunk |
|---|---|---|
| `1_blitimage_eredeti.nex` | a levélíró eredeti programja (zxnDDMA) | hegyek, csillag, hajók; O/P/Q/A mozgat. **Ez dönti el, hogy a CSpect tényleg tudja-e a zxnDDMA-t.** |
| `2_draw_image_ldirx.nex` | ugyanaz a jelenet a mi `draw_image`-ünkkel (zxnDDMA nélkül) | ugyanaz a kép, ~13 FPS (bal felül) |
| `3_draw_image_flip.nex` | mint a 2-es, tükrözéssel | alsó hegyek és csillag vízszintesen tükrözve, hajók fejjel lefelé |
| `4_flip_pelda.nex` | `examples/flip.lz80n` | a jelvény a repülés irányába néz, a hajók fejjel lefelé jönnek; O/P mozgat |

Futtatás:

```
CSpect.exe -zxnext -w3 1_blitimage_eredeti.nex
```

Ha a .NET futtatókörnyezet hiányzik, a CSpect szól. Feljegyzendő:

1. Az 1-es működik-e (ha igen, a CSpect jó a zxnDDMA tesztelésére), és mennyi
   az FPS-e.
2. A 2–4-es helyesen rajzol-e, mennyi az FPS (2, 3). Az `LDIRX`/`LDDRX` itt
   egy második emulátoron is ellenőrződik.
3. Képernyőkép mindegyikről.

## 4. Terv: zxnDDMA-s `draw_image`

- Induláskor (vagy az első rajzoláskor): **van-e zxnDDMA?** Az eredmény egy
  bájtban marad.
- Ha van, **256×192-ben** minden kép (átlátszó is) 2D átvitellel:
  - forrás: fizikai cím = `$40000 + lap × $2000 + sor × szélesség + oszlop`,
    cél: fizikai cím a rajzolt Layer 2 bankból (`$40000 + bank × $4000 +
    y × 256 + x`), célsortáv 256 (`$EF`). Az X,Y módot nem érdemes
    használni, mert az NR `$12`/`$13`-ra épít, a mi `layer2_flip`-ünk pedig
    nem az NR `$13`-ban tartja a rajzolt puffert;
  - **8K-s laponként egy átvitel**, mert nálunk egy sor sosem lóg át lapot
    (ha a szélesség nem osztója 8192-nek, a lap végén hézag marad; a
    levélíró rutinja ezen csúszik el 8K-nál nagyobb képeknél);
  - átlátszó kép: `$DF` bit 2, `$F3` = `$E3`;
  - `FLIP_X`: a forrás címe csökken (WR1 `$44`), a sor jobb végéről indul;
  - `FLIP_Y`: kérdés, hogy a `$EB` sortáv lehet-e negatív (a leírás csak
    annyit mond, hogy a 24 bites sorkezdethez adódik). Ha nem, akkor
    soronként egy rövid újratöltés (`$1D lo hi`, `$D7`, `$CF $87`), ahogy a
    leírás 2.9/1. pontja mutatja;
  - a végén `$C3` (reset), hogy a fizikai/átlátszó mód ne maradjon bekapcsolva
    (`dma_copy`, `layer2_copy`, a minták DMA-ja ezt használja);
  - figyelni kell: hardveres IM2 alatt a DMA várhat (leírás 2.9/10).
- 320×256 / 640×256: ott a képernyő oszloponként tárolt; először maradjon a
  mostani pixelenkénti út, később a leírás „column modes” része szerint.
- Ha nincs zxnDDMA: a mostani `LDIRX`/DMA út.
- **Tesztelés:** a tesztemulátor (`compiler/src/emu.rs`) megtanulja a
  zxnDDMA-t a leírásból. A levélíró `.nex`-ének ugyanazt kell rajzolnia, mint
  a mi `draw_image`-ünknek (az ő programja CSpecten működik, így ez az
  emulációt is ellenőrzi). A végső ellenőrzés CSpecten Windows alatt
  történik, a 3. pont szerinti tesztprogramokkal (zxnDDMA-val és nélküle,
  pixel-összevetéssel).

## 5. Válaszlevél a levélírónak (vázlat, angolul)

> Hi,
>
> You're right, and thank you for the pointer! I tested on JNext, which
> still emulates core 3.02, so I didn't know about the zxnDDMA yet. I've
> since read the zxnDDMA guide on the 26.11a card, and I'll try your
> program in CSpect tomorrow.
>
> One thing to watch if you use the routine with other pictures: LZ80N
> never lets a row of a picture cross an 8K page, so when the width doesn't
> divide 8192, each page ends with a few unused bytes. A single 2D transfer
> with row × width addressing then slips after the first page for pictures
> over 8 KB. Yours (256 wide, or under 8 KB) happen to be fine.
>
> Your routine gave me good ideas, and some are already in LZ80N for the
> next release:
>
> * `draw_image` and `draw_image_part` take an optional last argument,
>   `FLIP_X`, `FLIP_Y` or `FLIP_X | FLIP_Y`, in every Layer 2 mode.
> * Transparent pictures are drawn with the Z80N LDIRX instruction, about
>   3 times faster on any core.
> * Next: `draw_image` will use the zxnDDMA by itself on core 3.03, one
>   transfer per 8K page, and fall back to the current code on older cores.
>
> About NextBASIC: interesting idea, thanks. Keeping the "compile on the
> PC and on the Next" philosophy would be the key, as you say.
>
> Thanks again, and best regards,
> Zsolt
