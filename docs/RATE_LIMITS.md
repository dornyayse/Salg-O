# Rate limits

What somebody may try, or do, how often — `steel_event/src/rate_limit.rs`. Two shapes:
**strikes** for wrong tries at something guessable (so many and whoever tried is out for a
while, right answer or wrong; right use is never slowed), and an **allowance** for things that
cost the deployment storage or work.

| What | Counted by | Limit | Then |
|---|---|---|---|
| A race's results password, wrong | address | 10 in 10 minutes | out for 10 minutes |
| A venue's passphrase, wrong | device (address) | 10 in 10 minutes | out for 10 minutes |
| An API key that is not one | address | 3 in 30 minutes | out for 30 minutes |
| Races made | account | 20 an hour | refused until the oldest ages out |
| Organisations made | account | 5 an hour | the same |
| Imports of a whole race | account | 30 an hour | the same |
| Uploads (pictures, an organisation's files) | account | 60 an hour | the same |
| Reports through the form | address or account | `docs/FEEDBACK.md` | |
| Pairing codes, wrong | pairing | `pairing.rs` | |

A refusal is `429` with a sentence saying how long.

**The same wrong thing again is one strike.** A page left open with a password that has since
been changed asks with it on every refresh; that is not guessing, and ten refreshes would
otherwise shut out everybody behind that address. Ten *different* wrong ones do.

**A results password is not counted per race**: guessing one race's is the same act as
guessing another's. And somebody who is out is refused only while presenting a password — a
public race is still theirs to read.

**A venue's passphrase has two brakes.** The device that keeps guessing is out after ten. The
race's own pause (`venue.rs`, thirty wrong in a row from anybody, a minute) is for guesses
coming from many devices; at ten it let one phone shut every helper out.

## What is not here

- **Email sign-in links** are sent by Firebase from the browser and never pass this server;
  Firebase limits them itself (its console, *Authentication → Settings*).
- **Reading** — results, race pages, lists — has no per-address limit. At a race hundreds of
  people share one address, and what protects reading is that an answer is worked out once
  however many ask (`docs/PERFORMANCE.md`).
- **A tent's sync** is not an import and is not counted.
- **A flood from thousands of addresses** is not something a server of this size turns away
  by counting; that is a proxy's work, in front of it.

## Whose tries

A signed-in caller is their account. Anybody else is the address they came from
(`rate_limit::address`): **the last** of `X-Forwarded-For`, which is the one the deployment's
front door wrote — the first is the caller's own to invent — or the connection's own address on
a machine reached directly. Behind a second proxy that last address is the proxy's, the same
for everybody, so `STEEL_CLIENT_ADDRESS_HEADER` names the header that proxy says the caller in
(`cf-connecting-ip` for Cloudflare). Set it only where nothing but the proxy can reach the
server — as production is set up: `docs/DEPLOY_AZURE.md`, *The proxy*.

## Counted in memory

Per server. Two servers allow up to twice each number, and a restart forgets. Accepted: these
are a brake on guessing and on filling the store, not an account of anything. In tests the
limits are off unless a test asks (`rate_limit::enforced`), since a suite makes hundreds of
races as one made-up person.
