# bloodrust house style ("Blood Hex"), locked 2026-12-29 by Pete
Source: blood-llvm launch video, https://x.com/cargo_pete/status/2137833141574242479 (local copy /workspace/x-media/blood-llvm-style.mp4)
Applies to everything bloodrust: CLIs, site, posters, issue cards, videos, receipts.

## Colors
- Background: deep cool charcoal ~#16161A; panels ~#1C1C22 (defined by borders, not fills)
- Accent: neon crimson ~#F42A4A (alt #FF3344): progress bars, active states, highlights, stamps, splash cards
- Primary text: #FFFFFF. Secondary/HUD text: muted grey ~#888899

## Typography
- Hero/display: bold high-contrast serif (Bodoni / Playfair Display class). ONLY for giant numbers (5.32x), single-word slams (BLOOD.), titles. Sparing lowercase italic for emphasis.
- Data/UI: monospace (JetBrains Mono / SF Mono class) for timers, code, benchmarks, labels, numbers (bold).
- Extreme size contrast: hero numbers ~1/3 of frame; HUD micro-text tiny, UPPERCASE, separated by ` // `.

## Layout
- HUD framing: tiny uppercase metadata in margins (`BLOOD-LLVM // SINGLE-PASS BACKEND`), light corner crop marks.
- Strict grid: centered single stat, or rigid 2-column / 4-quadrant comparisons.
- Stat block: giant serif number + multiplier, thin mono subtext under it; units slightly smaller on the same baseline.

## Cards, badges
- Cards: 1px grey or muted-red outline, no solid fill. Winning/active card: 2-3px solid red top border.
- Badges (DONE, MATCH, PASS): solid red rectangle, white uppercase mono, tight padding.

## Texture
- Glow/bloom on white text and red elements; continuous film grain/noise; vignette. No scanlines/hex needed.

## Motion (video, animated CLI/web)
- Slow suspense build (rolling mechanical timers with motion blur, pacing red bar) -> silence + thud -> full-screen red flash slam (BLOOD.) -> hyper-kinetic montage.
- Hard cuts only in high-energy parts; panels/stamps slam in on drum hits; linear fast bars; rapid sequential MATCH stamps.

## Audio (video)
- Dark pulsing industrial intro, drop into heavy melodic metalcore (Bury Tomorrow / Wage War), frame-synced cuts. Never weak procedural audio.

## CLI mapping
- Truecolor: bg default terminal, crimson #F42A4A for headers/winners/badges, grey #888899 for meta, white for data.
- Header line: `BLOODRUST // <COMMAND> // <target>` uppercase grey micro.
- Receipts: big number line (bold, crimson for winner), thin mono subtext; `[ MATCH ]` / `[ DONE ]` red badges; 1-line bars with █ in crimson.
- Respect NO_COLOR and non-TTY (plain text), keep --json output unchanged.
