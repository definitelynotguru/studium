# Studium plugin protocol

Studium plugins are external processes: any language, no Rust linking, no
sandboxing beyond the operating system user. A plugin is a directory inside
`<database-stem>-plugins/` beside the database file (for the default database
that is `~/.local/share/studium/studium-plugins/<plugin-name>/`) holding a
`plugin.json` manifest:

```json
{
  "name": "DOI Uppercase",
  "version": "1.0.0",
  "command": ["python3", "plugin.py"],
  "hooks": ["item"]
}
```

- `command` is program plus arguments. Relative script paths resolve against
  the plugin directory, which is also the working directory.
- `hooks` declares which extension points the plugin implements. `item` is the
  stable hook: the plugin appears in item context menus as `<name> (plugin)`.

## The `item` hook

When invoked, Studium writes a JSON request on stdin:

```json
{
  "hook": "item",
  "items": [
    {
      "id": "…",
      "kind": "journalArticle",
      "title": "…",
      "fields": {"DOI": "10.1/abc", "date": "2024"},
      "creators": ["Lovelace, Ada"],
      "tags": ["systems"]
    }
  ]
}
```

The plugin writes a JSON response on stdout:

```json
{
  "operations": [
    {"op": "setField", "item_id": "…", "field": "DOI", "value": "10.1/ABC"},
    {"op": "addTag", "item_id": "…", "tag": "reviewed"},
    {"op": "removeTag", "item_id": "…", "tag": "outdated"}
  ],
  "message": "optional status line shown in the shell"
}
```

Operations apply through the same typed commands as the shell itself
(`UpdateItemFields`, `AddTag`, `RemoveTag`), so they carry provenance, sync
dirtying and undo semantics. Unknown operations and malformed item ids are
dropped during validation rather than reaching the store. A non-zero exit
status surfaces the plugin's stderr in the shell status bar.

## Rationale and scope

This seam deliberately mirrors what the reference ecosystem's plugins actually
do most: transform item metadata in bulk. It does not attempt in-process UI
extensibility; custom shell sections remain a separate architectural concern.
Because plugins are plain processes, they can also drive the `studium` CLI for
anything the operation vocabulary does not cover.

## Section hook

Manifests listing `"section"` in `hooks` contribute a read-only sidebar section
under the plugin's name. The host invokes the plugin with

```json
{"hook": "section", "items": []}
```

and renders any contributed rows:

```json
{"section_items": [{"title": "Unread papers", "detail": "12"}]}
```

Rows refresh on demand through the section's Refresh control. Sections are
presentational: mutations belong to the item hook's validated operations.
