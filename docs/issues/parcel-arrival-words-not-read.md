# Some arrival days in parcel emails are not turned into a date

**Status:** open · **Severity:** low · **Found:** 2026-12-14 (parcel finder, D202)

Two forms give a delivery with no arrival day:

- **A span of working days**, such as "3-5 working days". `mail-parcels` finds
  the words, but mxr has no reader for them. A reader needs the post day and the
  working days of the country.
- **Days in words of other languages**, such as "am Donnerstag". The crate reads
  English words and dates in digits only. It finds the parcel and its stage in
  about 30 languages.

Start in [`mail-parcels/src/arrival.rs`](https://github.com/planetaryescape/mail-parcels/blob/main/src/arrival.rs), which finds the words, and in
`crates/deliveries/src/arrival.rs`, which turns them into a date.
