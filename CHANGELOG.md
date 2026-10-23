# Changelog

## 0.2.0 — 2026-10-23

- Statistics are split by game variant (501 double out, 301 double in/out, Cricket, cut-throat, Around the Clock,
  each drill), with an overview card per variant; keys `0`–`9` switch between them.
- New charts: visits by score band, finishing doubles, Cricket marks per target, MPR and darts-per-leg trends,
  first 9 next to the average.
- Views that do not fit the window scroll with a visible scrollbar and keep room at the bottom;
  the game screen fits small windows better.

## 0.1.0 — 2026-10-09

First public version.

- X01, Cricket (standard and cut-throat) and Around the Clock for any number of players.
- Training: X01 solo, Checkout, Scoring and Bob's 27.
- Keyboard grammar for entering darts, multi-level undo, checkout hints.
- Unfinished games can be resumed from the history.
- Game history and statistics: averages over time, first 9, checkout %, heat map, Cricket MPR,
  training results, player comparison, date ranges.
- Local SQLite storage; optional sync to PostgreSQL or MySQL/MariaDB, with import on another computer.
- Colours and font follow the active Omarchy theme.
- English and Polish.
