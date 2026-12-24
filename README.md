# El pórtico

Diario personal para Omarchy. Elegí uno de tus tres libros, escribí a tu ritmo y tocá **Sellar ahora** para volver a leer la página sin poder modificarla. El título de la hoja muestra en qué libro estás escribiendo, incluso si lo renombraste.

![Escritura en un libro renombrado, con texto ficticio](docs/images/escritor.png)

[Guía de uso con capturas](docs/uso.md): cómo abrir el diario, guardar la clave de recuperación, renombrar libros y leer las hojas selladas. Las imágenes usan datos ficticios.

Desktop stoic journal built with Rust/Tauri, Firebase Auth/Firestore and
client-side encryption. The frontend lives in `web/` and talks to the native
backend through the single Tauri command documented in `web/bridge.md`:

```js
await window.__TAURI__.core.invoke('journal', { action, payload });
```

Rejections carry `{ code, message }` with a user-safe Spanish message. No
password, recovery key or plaintext journal content is included in errors or
logs.

## Implemented backend (`src-tauri/`)

- Fixed book ids `sombra`, `virtud`, `superyo`; default names `Mi Sombra`,
  `Mi Virtud`, `Mi Super Yo`; rename trims and validates non-empty names up to
  60 characters.
- **S2** — `pauseSeconds` is an integer from 1 to 30 (default 30), durable per
  account. `stash` durably appends encrypted hidden-draft fragments per book
  and account, keyed by `fragmentId` (idempotent; first committed content
  wins). The frontend owns the silent adjustable timer and the blanking of the
  sheet; the backend owns durability. Drafts survive restart and are only
  cleared after a durable seal.
- **S3** — `seal_now` atomically appends the final fragment, persists the
  combined immutable entry (durable create-only write with fsync), then
  durably clears the book draft to an encrypted tombstone and resolves `{}`
  without closing the application. Failure rejects and leaves the draft
  intact. The frontend then clears its editor, returns to the reader and loads
  the entries with the newest sealed sheet selected; the sealed sheet is shown
  read-only (`vuelve a la lectura`). Repeating the same `bookId` + `fragmentId`
  never duplicates an entry. `list_entries` returns chronological entries with
  ISO-8601 `createdAt`; there is no update/delete action for entries.
  `seal_now` combines non-blank fragments per field with `"\n\n"`, storing
  `Sin anotar.` when one side is empty (matches the visual source).
- **S4** — Firebase Auth REST (email/password, in-memory ID/refresh tokens) and
  Firestore REST sync. The UID always comes from the verified Firebase session,
  never from caller payload. Every local record and every Firestore document
  payload is encrypted before it leaves the client. The recovery key is user
  owned, returned once by `create_key`, never stored on disk or sent to
  Firebase, and verifies/unlocks the vault independently of Firebase account
  recovery.
- Tauri window configuration enables `app.withGlobalTauri` so the frontend
  bridge can call `window.__TAURI__.core.invoke('journal', ...)` exactly as
  documented in `web/bridge.md`. The app also sets a restrictive local-only
  CSP: local `'self'` scripts/styles/fonts, `data:` images only, no external
  origins and no `unsafe-inline`/`unsafe-eval`; `connect-src` is limited to
  Tauri IPC (`ipc: http://ipc.localhost`). The webview makes no network calls;
  Firebase Auth/Firestore networking happens in native Rust.
- Local-first storage under the platform app data directory:
  `accounts/<uid>/meta.enc`, `accounts/<uid>/drafts/<bookId>.enc`,
  `accounts/<uid>/entries/<bookId>/<entryId>.enc`. Writes use private file
  permissions where supported, temp file + fsync + atomic rename for
  replaceable records, and temp file + fsync + atomic hard-link create-new for
  immutable entries.

### Optional local sign-in and recovery preferences

`preferences.json` beside `accounts/` can hold the last opted-in email and a recovery file path per authenticated UID. These preferences are local, not synced or encrypted (private mode `0600` on Unix). Never put a secret in the filename. Choosing a file explicitly opts into remembering both the email and path. No password, session, token, file content or key is saved by this feature. The independent export the user chose to download **does** contain the key; protect it.

On Linux the native picker uses `/usr/bin/zenity`. If unavailable, manual unlock remains available. Only **Confirmar y desbloquear** opens the file, accepting regular UTF-8 text up to 64 KiB with one recovery code on its own line; on Unix select the file itself, not a symlink. Reselecting, cancelling or forgetting never overwrites the journal or deletes the export. See [Guía de uso](docs/uso.md#entrar-sin-volver-a-escribir-el-código-largo).

### Cryptography and audited libraries

- Rust `ring` 0.17 is the only cryptographic primitive provider: AES-256-GCM
  AEAD, HKDF-SHA256, SHA-256 and the OS CSPRNG (`SystemRandom`). It is the
  established/audited BoringSSL-backed implementation used instead of
  hand-written crypto.
- Recovery key: 32 random bytes (256-bit entropy) encoded as
  `epk1_<base64url-no-pad>`. Because it is generated full-entropy, a password
  KDF is unnecessary; the vault key is derived with HKDF-SHA256 using a domain
  salt binding the account UID (`el-portico:kdf-salt:v1:<uid>`).
- Every envelope uses a fresh 96-bit nonce and AAD binding
  `el-portico:v1:<uid>:<kind>[:<bookId>[:<entryId>]]`. Moving a file between
  accounts, books or records fails GCM authentication. The derived key is kept
  only in memory while unlocked and zeroed on drop.
- HTTP/TLS uses the `reqwest` blocking client with rustls (no native OpenSSL
  dependency); JSON/base64/serde handle encoding only. No JavaScript Firebase
  SDK and no Firebase Analytics are used.

### Recovery key constraints (read before relying on recovery)

- The user's independent copy of the recovery key is the only way to decrypt
  local or cloud ciphertext. Firebase email/password recovery, the project
  owner, and an administrator **cannot** decrypt or reset it.
- `create_key` refuses to run if the local account has any existing encrypted
  files or if the remote profile document already exists (an existing account
  never silently gets a replacement key). It saves the encrypted local meta and
  claims the profile/encrypted meta before returning the key.
- If the application crashes or closes after `create_key` persisted the key but
  before the user copies/downloads it, the existing journal is deliberately
  **not** overwritten or reset. The user then needs a previously saved copy of
  the recovery key; there is no administrative bypass. Do not claim an account
  is recoverable without that independent copy.
- Wrong keys are rejected without changing local or remote records. There is no
  key rotation in this version.

### Bundled public Firebase client configuration

The distributed client defaults to the public Firebase web client config (no
`.env` file, no private/admin credentials):

- project id: `el-portico-e82a0`
- public web API key: `AIzaSyDqrR3nEThWUfLL742KjVL-UxFxQ92UCr8`

This is a public web client identifier, not an admin secret; Firestore security
rules still enforce per-user access and all journal payloads are client-side
encrypted. Environment variables override the defaults for isolated tests and
emulators. When an override is present, no production endpoint is contacted by
tests: the Rust tests inject an in-memory `HttpTransport` or a localhost
one-shot test server, and the rules tests use Firebase emulators only.

| Variable | Purpose |
| --- | --- |
| `EL_PORTICO_FIREBASE_PROJECT_ID` | Override project id |
| `EL_PORTICO_FIREBASE_API_KEY` | Override public web API key |
| `EL_PORTICO_FIREBASE_AUTH_BASE_URL` | Override Identity Toolkit base URL (e.g. mock server) |
| `EL_PORTICO_FIREBASE_TOKEN_URL` | Override secure token refresh URL |
| `EL_PORTICO_FIRESTORE_BASE_URL` | Override Firestore REST base URL |
| `EL_PORTICO_FIREBASE_AUTH_EMULATOR_HOST` | e.g. `127.0.0.1:9099`; maps Auth/token URLs to localhost |
| `EL_PORTICO_FIRESTORE_EMULATOR_HOST` | e.g. `127.0.0.1:8080`; maps Firestore REST to `http://host/v1` |

### Firestore schema and rules (`firebase/`)

Per-user documents only; every non-profile document has a single `payload`
string field containing a client-side AES-256-GCM envelope:

- `users/{uid}` — create-only profile `{ schema: 1 }` (no key material)
- `users/{uid}/sealed_meta/main` — encrypted meta (book names, pause)
- `users/{uid}/encrypted_drafts/{bookId}` — encrypted draft or clear tombstone
- `users/{uid}/encrypted_entries/{bookId}__{entryId}` — immutable encrypted entry

`firebase/firestore.rules` allows only the authenticated owner, validates
`payload` shape/size, restricts book ids/entry id pattern, denies profile
update/delete, denies entry update/delete (immutable) and denies deletes for
meta/drafts. Unknown paths and unauthenticated requests are denied. Privileged
Firebase Admin SDK reads bypass rules, which is why confidentiality relies on
client-side encryption: Firestore only contains ciphertext plus UID/path/timing
metadata.

### Sync and gapped offline behavior

- `sync` is explicit and opportunistic; the frontend may call it after unlock.
  It requires an unlocked account. Tokens are refreshed with the refresh-token
  endpoint when close to expiry.
- Meta and drafts are last-write-wins by encrypted `updated_at`; cleared drafts
  are tombstones so a seal propagates without resurrecting old drafts. Entries
  are create-only both locally and remotely (Firestore `documents.createDocument`
  returns 409 if the document already exists, and the rules deny entry updates
  and deletes); existing sealed entries are never overwritten. If two devices sealed the same entry id with different
  content, local immutable entries are preserved and remote existing is left
  untouched (no merge/overwrite).
- After a successful sign-in + local unlock, local operations (`stash`, `seal_now`,
  `has_draft`, `list_entries`, `set_pause`, `rename_book`) make no network calls.
  Local unlock and decryption do not require Firestore. `sync` failures report
  `network_error`/`firestore_error` and never delete local data; retry later.
- **Known gaps:** Firebase Auth tokens are memory-only by design, so restarting
  the app requires network access to sign in again (offline restart cannot
  authenticate). On a brand-new device with no local meta, `unlock` reads the
  encrypted meta from Firestore once to verify the user key and load account
  preferences; it uses only the user key to decrypt and never sends key
  material. There is no offline queue indicator, no key rotation, and no
  server-side recovery.

## Environment setup (project-local toolchain, no global installs)

The development environment provides Rust under `el-portico/.toolchain` (ignored
by git). Use it from the project without installing anything globally or
outside the repo/temp:

```bash
cd el-portico
export RUSTUP_HOME="$PWD/.toolchain/rustup"
export CARGO_HOME="$PWD/.toolchain/cargo"
export PATH="$PWD/.toolchain/cargo/bin:$PATH"
cargo --version
```

For isolated emulator runs, set overrides inline (never commit `.env` files):

```bash
EL_PORTICO_FIREBASE_PROJECT_ID=demo-el-portico \
EL_PORTICO_FIREBASE_API_KEY=test-key \
EL_PORTICO_FIREBASE_AUTH_EMULATOR_HOST=127.0.0.1:9099 \
EL_PORTICO_FIRESTORE_EMULATOR_HOST=127.0.0.1:8080 \
cargo test --test backend
```

## Test paths

Run from `el-portico/src-tauri` with the project-local toolchain env above:

```bash
cargo test                       # all Rust suites, including remember_file and local_mock_seal_read
cargo test --test backend        # S2-S4 backend behavior, crypto, storage, sync, account isolation, races
cargo test --test http_transport # production reqwest/rustls JSON + form transport against localhost
cargo test --test config         # withGlobalTauri + restrictive local-only CSP with Tauri IPC
cargo check --all-targets        # lib, Tauri binary, tests
cargo build                      # native binary with embedded web assets
```

Behavior tests use fake transports and temporary directories under the system
temp dir (cleaned up on teardown); they never contact the bundled production
project or real Firebase.

### Firestore rules tests (`firebase/`)

Rules tests use the Firebase Emulator Suite only; no deployment is involved:

```bash
cd el-portico/firebase
npm install --no-fund --no-audit   # local node_modules only (ignored); no global install
firebase emulators:exec --only firestore --project demo-el-portico \
  "node test/firestore.rules.test.js"
```

`firebase/test/firestore.rules.test.js` covers owner access, cross-user and
anonymous denial, profile schema/update/delete denial, payload-only validation,
valid book ids, immutable entries (no update/delete) and unknown-path denial.
The Rust test suite does not require the emulator; rules tests require Java and
the local npm dev dependencies declared in `firebase/package.json`.

## Deployment and credential boundaries

Nothing is deployed by this repository setup. Do not deploy Firestore rules,
functions or hosting without explicit authorization. No private keys, service
account credentials, admin SDK credentials or `.env` files belong in this repo.
The bundled API key is the public Firebase web client key and must not be
confused with admin credentials; keep Firebase security rules deployed/updated
only through an authorized release process.
