# Studium local API

Studium exposes a small localhost HTTP API for programmable research workflows. It is intentionally local-first: the default bind address is `127.0.0.1:8642`, there is no remote authentication model, and the SQLite database remains the source of truth.

Start it with:

```sh
studium serve --addr 127.0.0.1:8642
```

JSON currently uses the same snake_case field names as Studium's serialized domain models. Command variant names use lower camel case because `LibraryCommand` is serialized with `rename_all = "camelCase"`.

## Routes

### `GET /api/health`

Returns service availability and version.

```json
{"ok":true,"service":"studium","version":"0.1.0"}
```

### `GET /api/items?limit=1000`

Returns top-level library items. Attachment, annotation, and child-note items are excluded until hierarchical item rows are exposed explicitly.

### `GET /api/item/<item-id>`

Returns one serialized item or `404`.

### `GET /api/search?q=memory%20safety&limit=20`

Searches the SQLite FTS5 index and returns serialized items. Trashed items are excluded.

### `GET /api/workspaces`

Returns research workspaces, including questions, hypotheses, evidence item ids, and reading queues.

### `GET /api/graph/<item-id>?depth=1`

Returns local graph edges, neighborhood depths, and cached external scholarly works associated with the item.

### `POST /api/commands`

Applies one typed `LibraryCommand` against the same command executor used by the CLI and tests.

Example:

```sh
curl -X POST http://127.0.0.1:8642/api/commands \
  -H 'Content-Type: application/json' \
  -d '{"command":"addTag","payload":{"item_id":"01a26a45-2365-7412-9108-ae481a83aba8","tag":"rust"}}'
```

Response:

```json
{"event":"itemUpdated","payload":{"item_id":"01a26a45-2365-7412-9108-ae481a83aba8"}}
```

Supported command variants are defined in `crates/studium-core/src/commands.rs`: `createItem`, `updateItemFields`, `updateItemCreators`, `addTag`, `removeTag`, `createCollection`, `moveItemToCollection`, `removeItemFromCollection`, `renameCollection`, `deleteCollection`, `addGraphEdge`, `upsertWorkspace`, `createNote`, `upsertNote`, `upsertAnnotation`, `deleteAnnotation`, `trashItem`, `restoreItem`, `upsertSavedSearch`, and `deleteSavedSearch`.

## Security posture

Do not expose this server beyond localhost yet. It has no authentication or TLS because it is designed as a loopback automation endpoint. A future connector-facing API needs explicit capability tokens, origin validation, and a compatibility audit before non-loopback use.

Advanced and saved searches are domain-level query objects in `crates/studium-core/src/model.rs`. The local command endpoint can persist saved searches; execution is currently exposed through the CLI/store path and will become an explicit API query route when the native advanced-search builder lands.
