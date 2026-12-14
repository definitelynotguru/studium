use super::*;

pub(crate) fn bibliographic_duplicate_key(item: &Item) -> Option<String> {
    if item.deleted
        || matches!(
            item.kind,
            ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
        )
    {
        return None;
    }
    let title = item
        .title()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() {
        return None;
    }
    let creator = item
        .creators
        .first()
        .map(|creator| creator.name.display().to_lowercase())
        .unwrap_or_default();
    let year = item
        .fields
        .get("date")
        .map(|value| value.as_text())
        .and_then(|date| date.get(..4).map(str::to_owned))
        .unwrap_or_default();
    Some(format!("{title}|{creator}|{year}"))
}

pub(crate) fn duplicate_item_ids(items: &[Item]) -> BTreeSet<ItemId> {
    let mut groups: BTreeMap<String, Vec<ItemId>> = BTreeMap::new();
    for item in items {
        if let Some(key) = bibliographic_duplicate_key(item) {
            groups.entry(key).or_default().push(item.id);
        }
    }
    groups
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect()
}

pub(crate) fn duplicate_group_indices(items: &[Item], item_id: ItemId) -> Vec<usize> {
    let Some(item) = items.iter().find(|item| item.id == item_id) else {
        return Vec::new();
    };
    let Some(key) = bibliographic_duplicate_key(item) else {
        return Vec::new();
    };
    let mut indices = items
        .iter()
        .enumerate()
        .filter(|(_, candidate)| bibliographic_duplicate_key(candidate).as_ref() == Some(&key))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    indices.sort_by(|left, right| {
        items[*left]
            .created_at
            .cmp(&items[*right].created_at)
            .then_with(|| {
                items[*left]
                    .id
                    .to_string()
                    .cmp(&items[*right].id.to_string())
            })
    });
    indices
}

pub(crate) fn duplicate_partners(items: &[Item], item_id: ItemId) -> Vec<ItemId> {
    duplicate_group_indices(items, item_id)
        .into_iter()
        .filter_map(|index| {
            let item = items.get(index)?;
            (item.id != item_id).then_some(item.id)
        })
        .collect()
}

pub(crate) fn duplicate_field_differences(
    primary: &Item,
    duplicate: &Item,
) -> Vec<(String, String, String)> {
    let keys = primary
        .fields
        .keys()
        .chain(duplicate.fields.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    keys.into_iter()
        .filter_map(|key| {
            let primary_value = primary
                .fields
                .get(&key)
                .map(MetadataValue::as_text)
                .unwrap_or_default();
            let duplicate_value = duplicate
                .fields
                .get(&key)
                .map(MetadataValue::as_text)
                .unwrap_or_default();
            (primary_value != duplicate_value).then_some((key, primary_value, duplicate_value))
        })
        .collect()
}

pub(crate) fn duplicate_field_choice(
    choices: &BTreeMap<(ItemId, ItemId, String), bool>,
    primary: &Item,
    duplicate: &Item,
    field: &str,
    primary_value: &str,
    duplicate_value: &str,
) -> bool {
    choices
        .get(&(primary.id, duplicate.id, field.to_owned()))
        .copied()
        .unwrap_or_else(|| primary_value.trim().is_empty() && !duplicate_value.trim().is_empty())
}

pub(crate) fn duplicate_field_overrides(
    choices: &BTreeMap<(ItemId, ItemId, String), bool>,
    primary: &Item,
    duplicate: &Item,
) -> BTreeMap<String, MetadataValue> {
    duplicate_field_differences(primary, duplicate)
        .into_iter()
        .filter_map(|(field, primary_value, duplicate_value)| {
            let key = (primary.id, duplicate.id, field.clone());
            let use_duplicate = choices.get(&key).copied()?;
            Some((
                field,
                MetadataValue::Text(if use_duplicate {
                    duplicate_value
                } else {
                    primary_value
                }),
            ))
        })
        .collect()
}

pub(crate) fn select_duplicate_primary(s: &mut State, item_index: usize) {
    if s.items.get(item_index).is_some() {
        s.selected = item_index;
        s.refresh_graph_context();
        s.status = "Selected duplicate merge primary".to_owned();
    }
}

pub(crate) fn merge_selected_duplicate(s: &mut State) {
    let Some(primary_index) = s.items.get(s.selected).map(|_| s.selected) else {
        return;
    };
    let Some(primary_item) = s.items.get(primary_index).cloned() else {
        return;
    };
    let primary_item_id = primary_item.id;
    let partner_ids = duplicate_partners(&s.items, primary_item_id);
    if partner_ids.is_empty() {
        s.status = "No duplicate candidate is available to merge".to_owned();
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library for duplicate merge".to_owned();
        return;
    };
    let mut merged = 0usize;
    let mut last_title = String::new();
    for duplicate_item_id in partner_ids {
        let Some(duplicate_item) = s
            .items
            .iter()
            .find(|item| item.id == duplicate_item_id)
            .cloned()
        else {
            continue;
        };
        last_title = duplicate_item.title();
        let field_overrides =
            duplicate_field_overrides(&s.duplicate_field_choices, &primary_item, &duplicate_item);
        if let Err(error) = store.apply(studium_core::LibraryCommand::MergeItems {
            primary_item_id,
            duplicate_item_id,
            field_overrides,
        }) {
            s.status = format!("Could not merge duplicate: {error}");
            return;
        }
        merged += 1;
    }
    if let Ok(mut items) = store.list_items(10_000) {
        if let Ok(mut trashed) = store.list_trash_items(10_000) {
            items.append(&mut trashed);
            s.items = items;
        }
    }
    s.child_links = store.child_item_links().unwrap_or_default();
    s.note_texts = store
        .all_notes()
        .unwrap_or_default()
        .into_iter()
        .map(|note| (note.item_id, note.plain_text))
        .collect();
    s.collections = store
        .list_collections(primary_item.library_id)
        .unwrap_or_default();
    s.workspaces = store
        .workspaces(primary_item.library_id)
        .unwrap_or_default();
    s.duplicate_field_choices
        .retain(|(primary, _, _), _| *primary != primary_item_id);
    s.selected = s
        .items
        .iter()
        .position(|item| item.id == primary_item_id)
        .unwrap_or(0);
    s.refresh_graph_context();
    s.status = if merged > 1 {
        format!("Merged {merged} duplicates into the primary item")
    } else {
        format!("Merged duplicate '{last_title}'")
    };
}

pub(crate) fn unfiled_item_ids(items: &[Item], collections: &[Collection]) -> BTreeSet<ItemId> {
    let filed = collections
        .iter()
        .flat_map(|collection| collection.item_ids.iter().copied())
        .collect::<BTreeSet<_>>();
    items
        .iter()
        .filter(|item| {
            !item.deleted
                && !filed.contains(&item.id)
                && !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
        })
        .map(|item| item.id)
        .collect()
}
