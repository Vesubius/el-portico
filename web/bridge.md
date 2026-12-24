# Native bridge contract (`journal` command)

The static frontend in `web/` talks to the Rust/Tauri side through exactly one
Tauri command:

```js
await window.__TAURI__.core.invoke('journal', { action, payload });
```

- `action` is one of the strings below.
- `payload` is always a JSON object.
- Mutations return `{}` unless a result is documented; after a mutation the
  frontend refetches `state` (and `list_entries`/`has_draft` when relevant).
- Rejections carry a user-safe Spanish message (string or `{ code, message }`).
  They must never contain passwords, recovery keys, plaintext, or other secrets.
  The frontend never logs payloads, results, or errors.
- Rust owns Firebase auth, client-side encryption, key recovery, durable local
  storage and sync. All account data, drafts and entries are account-bound and
  encrypted client-side before persisting or syncing; no privileged database
  reader can decrypt them.

Fixed book ids are `sombra`, `virtud` and `superyo`; default names are
`Mi Sombra`, `Mi Virtud` and `Mi Super Yo`. Users can rename any book.

## Actions

### `state`

Payload: `{}`

Result:

```json
{
  "signedIn": true,
  "unlocked": true,
  "email": "persona@ejemplo.com",
  "books": [
    { "id": "sombra", "name": "Mi Sombra" },
    { "id": "virtud", "name": "Mi Virtud" },
    { "id": "superyo", "name": "Mi Super Yo" }
  ],
  "pauseSeconds": 30
}
```

- `signedIn`: a Firebase account session exists.
- `unlocked`: the local encryption key is available for this session.
- `email`: present when signed in; identifying label only.
- `books`: ordered list of the three fixed ids with the account's current names.
- `pauseSeconds`: integer from 1 to 30 (durable account preference).

When `signedIn` is true and `unlocked` is false, the frontend shows the key
recovery UI and does not call data actions.

### `sign_up`

Payload: `{ "email": "string", "password": "string" }`

Result: `{}`

Both credential actions accept an optional boolean `rememberEmail`. After successful authentication, `true` saves the verified email and `false` clears a matching suggestion. Omission leaves it alone. If the local preference cannot be updated, authentication still succeeds and returns `{ "preferenceWarning": "…" }` instead. Neither action saves the password or tokens.

Creates the account session. It does **not** create the encryption key: the
frontend then calls `create_key` (new accounts) or shows the key setup screen.
Refetch `state` afterwards.

### `sign_in`

Payload: `{ "email": "string", "password": "string" }`

Result: `{}`

Signs in an existing account. Refetch `state`; if `unlocked` is false the
frontend offers `unlock` or explicitly confirmed `unlock_recovery_file`. Never call `create_key`
as part of a normal sign-in.

### `create_key`

Payload: `{}`

Result: `{ "recoveryKey": "string" }`

Creates the account's client-side encryption key, persists encrypted metadata and
returns the one-time recovery key that restores the encryption key
independently of Firebase. The frontend displays it once, lets the user
copy/download it, and only continues after explicit acknowledgement. It then
refetches `state`; if the session is still locked, the frontend calls `unlock`
with the returned key. This action is kept distinct from `unlock`.

### `unlock`

Payload: `{ "recoveryKey": "string" }`

Result: `{}`

Restores/unlocks the local encryption key from the recovery key without
depending on Firebase. Refetch `state` afterwards.

### Local convenience actions

All five take exactly `{}`. Paths and account identifiers are not accepted.

| Action | Result | Effect |
| --- | --- | --- |
| `remembered_email` | `{ "email": string or null }` | Signed-out prefill only; never authenticates. |
| `recovery_file` | `{ "name": basename or null }` | Returns this session UID's selection without opening it. |
| `choose_recovery_file` | `{ "name": basename or null }` | Opens the native picker. Selection remembers email + path; cancel returns the previous name. No file read. |
| `unlock_recovery_file` | `{}` | Only on the user's separate confirmation. Reads at most 64 KiB plus one overflow byte, then uses normal key verification. No file content or key is returned. |
| `forget_recovery_file` | `{}` | Removes only this UID's path and a matching email suggestion; never deletes the chosen file. |

Except for `remembered_email`, all require an authenticated native session. A file error does not create a key or replace the diary: offer reselect, forget and manual `unlock`.

### `sign_out`

Payload: `{}`

Result: `{}`

Clears the local session and locked key material. Refetch `state`.

### `set_pause`

Payload: `{ "seconds": 30 }`

Result: `{}`

`seconds` must be an integer from 1 to 30 (maximum 30 s). Durable account
preference. Refetch `state`.

### `rename_book`

Payload: `{ "bookId": "sombra | virtud | superyo", "name": "string" }`

Result: `{}`

Trims/validates a non-empty name of at most 60 characters, persists it
account-bound, then returns. Refetch `state`.

### `stash`

Payload:

```json
{
  "bookId": "sombra",
  "fragmentId": "client-generated-id",
  "outside": "string",
  "inside": "string"
}
```

Result: `{}` — durably committed before resolving.

Idempotent durable append: the fragment is encrypted and appended to the book's
hidden draft (behind the sheet), keyed by `fragmentId`. Repeating the same
`bookId` + `fragmentId` must not duplicate it (the first committed content
wins). The hidden draft survives application restart and is per book/account.
The frontend clears the captured sheet text only after this promise resolves;
text typed while the request is in flight is preserved.

### `has_draft`

Payload: `{ "bookId": "sombra | virtud | superyo" }`

Result: `{ "hasDraft": true }`

Reports whether hidden stashed fragments exist for the book. The frontend uses
this to enable sealing recovered text and to show the "texto guardado detrás"
state without exposing the fragments.

### `seal_now`

Payload:

```json
{
  "bookId": "sombra",
  "fragmentId": "client-generated-id",
  "outside": "string",
  "inside": "string"
}
```

Result: `{}` — the command is durable, atomic and idempotent; it does not close the application.

Atomically, before resolving:

1. durably append the final fragment keyed by `fragmentId` (idempotent: retrying
   the same `bookId` + `fragmentId` never duplicates);
2. combine all hidden draft fragments plus the final fragment for that book, in
   append order, joining non-blank fragments per field with a blank line
   (`"\n\n"`), into one immutable sealed entry for the account;
3. clear that book's hidden draft.

The Tauri command resolves after the durable seal and draft clear; it does not
exit the process or close the window. The frontend then clears its editor and
returns to the reader (`applyViewDom('reader')` / `loadEntries` with the newest
sealed sheet selected), where the sheet is shown read-only. If persistence
fails, reject with a user-safe message and leave the draft and editor content
intact (no reader transition). The frontend disables editing and clears its
editor only after the promise resolves; it shows no simulated close screen and
offers no reopen.

### `list_entries`

Payload: `{ "bookId": "sombra | virtud | superyo" }`

Result:

```json
{
  "entries": [
    {
      "id": "string",
      "createdAt": "ISO-8601 string",
      "outside": "string",
      "inside": "string"
    }
  ]
}
```

Returns only sealed, immutable entries for the signed-in account and book,
chronological oldest to newest. Sealed entries can never be edited or deleted
by the frontend.

### `sync`

Payload: `{}`

Result: `{}`

Rust-side synchronization hook (encrypted account data). The frontend calls it
opportunistically after unlock/online; failures are non-fatal and must not
expose secrets.
