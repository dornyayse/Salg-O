# The name

What the about page (`steel_ui/src/routes/about.tsx`) is written from. Beside it, `/support` says
where to turn — a person to write to, the public board, a private way for a security problem —
and `lib/sourceCode.ts` holds the three addresses both use.

## Salg-O, and steel

**Salg-O** is the name people see — the website ([salg-o.hu](https://salg-o.hu)), the apps,
the store listings. **steel** is the code's own name and stays inside it: the repository, the
crates, the app id (`hu.dornyayse.steel`), the Windows install folder. Changing the inside
names would strand every installed copy for nothing anybody sees. `APP_NAME` in
`steel_ui/src/lib/brand.ts` and `steel_app/src/lib.rs` is where the shown name comes from.

From Salgótarjáni Dornyay SE, the club that makes it.

## Pronunciation

*A salgó magyar szó kiejtése* — how the Hungarian word *salgó* is said:

- **IPA:** `[ˈʃɒlɡoː]`
- **In English, roughly:** *shol-goh* — a short, deep *o* in the first syllable and a long *ó*
  in the second.

*Magyarul: IPA (nemzetközi fonetikus átírás) `[ˈʃɒlɡoː]`; angolos közelítő átírás: shol-goh
(rövid, mély o-val az első szótagban és hosszú ó-val a másodikon).*

The stress is on the first syllable, as on every Hungarian word, and the *s* is the English
*sh*: Hungarian writes the English *s* sound as *sz*.

## The wordmark

"Salg-O" set in Plus Jakarta Sans, with the final **O** a little larger and lowered so it sits
centred on the hyphen (`APP_NAME_O` in `brand.ts`: scale 1.12, measured centres of the hyphen
and the O). Drawn by `AppName` everywhere the app writes its own name; titles and places the
app does not draw keep the plain text. The mark beside it is the control flag with a compass
needle (`steel_ui/public/logo.svg`).
