// Module extracted from main.rs during modularization.
use super::*;

pub(crate) fn library_rows_ordered(
    items: &[Item],
    links: &[ChildItemLink],
    collection_items: Option<&BTreeSet<ItemId>>,
    query: &str,
    expanded: &BTreeSet<ItemId>,
    advanced_query: Option<&AdvancedSearchQuery>,
    required_tags: &BTreeSet<String>,
    note_texts: &BTreeMap<ItemId, String>,
    sort: Option<(LibrarySortColumn, bool)>,
) -> Vec<LibraryRow> {
    let mut rows = Vec::new();
    let mut item_indices = (0..items.len()).collect::<Vec<_>>();
    if let Some((column, ascending)) = sort {
        item_indices.sort_by(|left, right| {
            let left_item = &items[*left];
            let right_item = &items[*right];
            let ordering = match column {
                LibrarySortColumn::Title => left_item
                    .title()
                    .to_lowercase()
                    .cmp(&right_item.title().to_lowercase()),
                LibrarySortColumn::Creator => left_item
                    .creators
                    .first()
                    .map(|creator| creator.name.display().to_lowercase())
                    .unwrap_or_default()
                    .cmp(
                        &right_item
                            .creators
                            .first()
                            .map(|creator| creator.name.display().to_lowercase())
                            .unwrap_or_default(),
                    ),
                LibrarySortColumn::Date => {
                    let left = left_item
                        .fields
                        .get("date")
                        .map(|value| value.as_text())
                        .unwrap_or_default();
                    let right = right_item
                        .fields
                        .get("date")
                        .map(|value| value.as_text())
                        .unwrap_or_default();
                    left.cmp(&right)
                }
                LibrarySortColumn::Publication => {
                    let left = left_item
                        .fields
                        .get("publication")
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    let right = right_item
                        .fields
                        .get("publication")
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    left.cmp(&right)
                }
                LibrarySortColumn::Doi | LibrarySortColumn::Url => {
                    let field = if column == LibrarySortColumn::Doi {
                        "doi"
                    } else {
                        "url"
                    };
                    let left = left_item
                        .fields
                        .get(field)
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    let right = right_item
                        .fields
                        .get(field)
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    left.cmp(&right)
                }
                LibrarySortColumn::Added => left_item.created_at.cmp(&right_item.created_at),
                LibrarySortColumn::Modified => left_item.modified_at.cmp(&right_item.modified_at),
            };
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        });
    }
    for item_index in item_indices {
        let item = &items[item_index];
        if item.deleted {
            continue;
        }
        if matches!(
            item.kind,
            ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
        ) {
            continue;
        }
        if let Some(member_ids) = collection_items {
            if !member_ids.contains(&item.id) {
                continue;
            }
        }
        if !query.is_empty() && !subtree_matches(items, links, item.id, query, 0, note_texts) {
            continue;
        }
        if advanced_query.is_some_and(|search| !search.matches(item)) {
            continue;
        }
        if !required_tags
            .iter()
            .all(|tag| item.tags.iter().any(|candidate| candidate == tag))
        {
            continue;
        }
        let has_children = links.iter().any(|link| link.parent_item_id == item.id);
        rows.push(LibraryRow {
            item_index,
            depth: 0,
            has_children,
        });
        if expanded.contains(&item.id) {
            append_child_rows(
                items, links, item.id, query, expanded, 1, &mut rows, note_texts,
            );
        }
    }
    rows
}

pub(crate) fn trash_rows(
    items: &[Item],
    links: &[ChildItemLink],
    query: &str,
    expanded: &BTreeSet<ItemId>,
    note_texts: &BTreeMap<ItemId, String>,
) -> Vec<LibraryRow> {
    // trashed children nest under trashed parents exactly like the library
    // hierarchy; everything else surfaces at the top level
    let mut rows = Vec::new();
    for (item_index, item) in items.iter().enumerate() {
        if !item.deleted || !item_matches_query(item, query, note_texts) {
            continue;
        }
        let parent_is_trashed = links.iter().any(|link| {
            link.child_item_id == item.id
                && items
                    .iter()
                    .any(|parent| parent.id == link.parent_item_id && parent.deleted)
        });
        if parent_is_trashed {
            continue;
        }
        let has_children = links.iter().any(|link| {
            link.parent_item_id == item.id
                && items
                    .iter()
                    .any(|child| child.id == link.child_item_id && child.deleted)
        });
        rows.push(LibraryRow {
            item_index,
            depth: 0,
            has_children,
        });
        if expanded.contains(&item.id) {
            append_trash_child_rows(
                items, links, item.id, query, expanded, 1, &mut rows, note_texts,
            );
        }
    }
    rows
}

pub(crate) fn append_trash_child_rows(
    items: &[Item],
    links: &[ChildItemLink],
    parent_id: ItemId,
    query: &str,
    expanded: &BTreeSet<ItemId>,
    depth: usize,
    rows: &mut Vec<LibraryRow>,
    note_texts: &BTreeMap<ItemId, String>,
) {
    if depth > 16 {
        return;
    }
    let mut children = links
        .iter()
        .filter(|link| link.parent_item_id == parent_id)
        .filter_map(|link| {
            items
                .iter()
                .position(|item| item.id == link.child_item_id && item.deleted)
                .map(|index| (index, link.clone()))
        })
        .collect::<Vec<_>>();
    children.sort_by_key(|(index, _)| items[*index].title().to_lowercase());
    for (item_index, _) in children {
        if !items[item_index].deleted {
            continue;
        }
        if !item_matches_query(&items[item_index], query, note_texts) {
            continue;
        }
        let has_children = links.iter().any(|link| {
            link.parent_item_id == items[item_index].id
                && items
                    .iter()
                    .any(|child| child.id == link.child_item_id && child.deleted)
        });
        rows.push(LibraryRow {
            item_index,
            depth,
            has_children,
        });
        if expanded.contains(&items[item_index].id) {
            append_trash_child_rows(
                items,
                links,
                items[item_index].id,
                query,
                expanded,
                depth + 1,
                rows,
                note_texts,
            );
        }
    }
}

pub(crate) fn append_child_rows(
    items: &[Item],
    links: &[ChildItemLink],
    parent_id: ItemId,
    query: &str,
    expanded: &BTreeSet<ItemId>,
    depth: usize,
    rows: &mut Vec<LibraryRow>,
    note_texts: &BTreeMap<ItemId, String>,
) {
    if depth > 16 {
        return;
    }
    let mut children = links
        .iter()
        .filter(|link| link.parent_item_id == parent_id)
        .filter_map(|link| {
            items
                .iter()
                .position(|item| item.id == link.child_item_id)
                .map(|index| (index, link.clone()))
        })
        .collect::<Vec<_>>();
    children.sort_by_key(|(index, _)| items[*index].title().to_lowercase());
    for (item_index, _) in children {
        if items[item_index].deleted {
            continue;
        }
        if !query.is_empty()
            && !subtree_matches(items, links, items[item_index].id, query, depth, note_texts)
        {
            continue;
        }
        let has_children = links
            .iter()
            .any(|link| link.parent_item_id == items[item_index].id);
        rows.push(LibraryRow {
            item_index,
            depth,
            has_children,
        });
        if expanded.contains(&items[item_index].id) {
            append_child_rows(
                items,
                links,
                items[item_index].id,
                query,
                expanded,
                depth + 1,
                rows,
                note_texts,
            );
        }
    }
}

pub(crate) fn subtree_matches(
    items: &[Item],
    links: &[ChildItemLink],
    item_id: ItemId,
    query: &str,
    depth: usize,
    note_texts: &BTreeMap<ItemId, String>,
) -> bool {
    if depth > 16 {
        return false;
    }
    let Some(item) = items.iter().find(|item| item.id == item_id) else {
        return false;
    };
    if item_matches_query(item, query, note_texts) {
        return true;
    }
    links
        .iter()
        .filter(|link| link.parent_item_id == item_id)
        .any(|link| {
            subtree_matches(
                items,
                links,
                link.child_item_id,
                query,
                depth + 1,
                note_texts,
            )
        })
}

pub(crate) fn item_matches_query(
    item: &Item,
    query: &str,
    note_texts: &BTreeMap<ItemId, String>,
) -> bool {
    query.is_empty()
        || item.title().to_lowercase().contains(query)
        || item
            .creators
            .iter()
            .any(|creator| creator.name.display().to_lowercase().contains(query))
        || item
            .tags
            .iter()
            .any(|tag| tag.to_lowercase().contains(query))
        || note_texts
            .get(&item.id)
            .is_some_and(|text| text.to_lowercase().contains(query))
        || item
            .fields
            .get("_fullText")
            .is_some_and(|text| text.as_text().to_lowercase().contains(query))
}

pub(crate) fn create_collection_from_editor(s: &mut State) {
    let name = s.collection_name.text.trim().to_owned();
    if name.is_empty() {
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| store.ensure_library("My Library").ok())
    {
        Some(library_id) => library_id,
        None => {
            s.status = "Could not create library".to_owned();
            return;
        }
    };
    let parent_id = s
        .selected_collection
        .and_then(|index| s.collections.get(index))
        .map(|collection| collection.id);
    let collection = Collection {
        id: studium_core::CollectionId::new(),
        library_id,
        parent_id,
        name: name.clone(),
        item_ids: Default::default(),
    };
    if store
        .apply(studium_core::LibraryCommand::CreateCollection {
            collection: collection.clone(),
        })
        .is_err()
    {
        s.status = "Could not create collection".to_owned();
        return;
    }
    s.collections.push(collection);
    s.collections
        .sort_by_key(|collection| collection.name.to_lowercase());
    s.selected_collection = s
        .collections
        .iter()
        .position(|candidate| candidate.name == name);
    s.selected_workspace = None;
    s.collection_name = TextEdit::default();
    s.sidebar_panel = None;
    s.status = format!("Created collection {name}");
}

pub(crate) fn rename_selected_collection(s: &mut State) {
    let Some(index) = s.selected_collection else {
        s.status = "Select a collection before renaming".to_owned();
        return;
    };
    let name = s.collection_name.text.trim().to_owned();
    if name.is_empty() {
        s.status = "Enter the new collection name".to_owned();
        return;
    }
    let Some(collection_id) = s.collections.get(index).map(|collection| collection.id) else {
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if !apply_undoable(
        s,
        &mut store,
        studium_core::LibraryCommand::RenameCollection {
            collection_id,
            name: name.clone(),
        },
        "rename collection",
    ) {
        s.status = "Could not rename collection".to_owned();
        return;
    }
    s.collections[index].name = name.clone();
    s.collections
        .sort_by_key(|collection| collection.name.to_lowercase());
    s.selected_collection = s
        .collections
        .iter()
        .position(|collection| collection.id == collection_id);
    s.collection_name = TextEdit::default();
    s.sidebar_panel = None;
    s.status = format!("Renamed collection {name}");
}

pub(crate) fn delete_selected_collection(s: &mut State) {
    let Some(index) = s.selected_collection else {
        s.status = "Select a collection before deleting".to_owned();
        return;
    };
    let Some(collection) = s.collections.get(index).cloned() else {
        return;
    };
    let mut descendants = BTreeSet::from([collection.id]);
    let mut changed = true;
    while changed {
        changed = false;
        for candidate in &s.collections {
            if candidate
                .parent_id
                .is_some_and(|parent| descendants.contains(&parent))
                && descendants.insert(candidate.id)
            {
                changed = true;
            }
        }
    }
    let descendant_count = descendants.len().saturating_sub(1);
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::DeleteCollection {
            collection_id: collection.id,
            trash_items: false,
        })
        .is_err()
    {
        s.status = "Could not delete collection".to_owned();
        return;
    }
    s.collections
        .retain(|candidate| !descendants.contains(&candidate.id));
    s.selected_collection = None;
    s.collection_name = TextEdit::default();
    s.status = if descendant_count == 0 {
        format!(
            "Deleted collection {}; items remain in the library",
            collection.name
        )
    } else {
        format!(
            "Deleted collection {} and {descendant_count} subcollections; items remain in the library",
            collection.name
        )
    };
}

pub(crate) const ADVANCED_FIELDS: [SearchField; 9] = [
    SearchField::Any,
    SearchField::Title,
    SearchField::Creator,
    SearchField::Tag,
    SearchField::Date,
    SearchField::Doi,
    SearchField::Publication,
    SearchField::Abstract,
    SearchField::ItemKind,
];

pub(crate) const ADVANCED_OPERATORS: [SearchOperator; 8] = [
    SearchOperator::Contains,
    SearchOperator::DoesNotContain,
    SearchOperator::Is,
    SearchOperator::IsNot,
    SearchOperator::BeginsWith,
    SearchOperator::EndsWith,
    SearchOperator::IsEmpty,
    SearchOperator::IsNotEmpty,
];

pub(crate) fn search_field_label(field: SearchField) -> &'static str {
    match field {
        SearchField::Any => "Any",
        SearchField::Title => tr("Title"),
        SearchField::Creator => tr("Creator"),
        SearchField::Tag => "Tag",
        SearchField::Date => tr("Date"),
        SearchField::Doi => "DOI",
        SearchField::Publication => tr("Publication"),
        SearchField::Abstract => "Abstract",
        SearchField::ItemKind => "Kind",
    }
}

pub(crate) fn search_operator_label(operator: SearchOperator) -> &'static str {
    match operator {
        SearchOperator::Contains => "contains",
        SearchOperator::DoesNotContain => "not contains",
        SearchOperator::Is => "is",
        SearchOperator::IsNot => "is not",
        SearchOperator::BeginsWith => "begins",
        SearchOperator::EndsWith => "ends",
        SearchOperator::IsEmpty => "empty",
        SearchOperator::IsNotEmpty => "not empty",
    }
}

pub(crate) fn cycle_advanced_field(s: &mut State, index: usize) {
    let Some(clause) = s.advanced_clauses.get_mut(index) else {
        return;
    };
    let position = ADVANCED_FIELDS
        .iter()
        .position(|field| *field == clause.field)
        .unwrap_or(0);
    clause.field = ADVANCED_FIELDS[(position + 1) % ADVANCED_FIELDS.len()];
}

pub(crate) fn cycle_advanced_operator(s: &mut State, index: usize) {
    let Some(clause) = s.advanced_clauses.get_mut(index) else {
        return;
    };
    let position = ADVANCED_OPERATORS
        .iter()
        .position(|operator| *operator == clause.operator)
        .unwrap_or(0);
    clause.operator = ADVANCED_OPERATORS[(position + 1) % ADVANCED_OPERATORS.len()];
}

/// Opening the advanced builder with text in the quicksearch field seeds the
/// first clause from it, matching the reference quicksearch-to-advanced
/// conversion; a single default empty clause is replaced, existing edits are
/// left untouched.
pub(crate) fn seed_advanced_builder_from_quicksearch(s: &mut State) {
    let query = s.filter.text.trim();
    if query.is_empty() {
        return;
    }
    let untouched =
        s.advanced_clauses.len() == 1 && s.advanced_clauses[0].value.text.trim().is_empty();
    if !untouched {
        return;
    }
    s.advanced_clauses[0].value = TextEdit::new(query.to_owned());
}

pub(crate) fn add_advanced_clause(s: &mut State) {
    s.advanced_clauses.push(AdvancedClauseEditor::default());
}

pub(crate) fn remove_advanced_clause(s: &mut State, index: usize) {
    if s.advanced_clauses.len() > 1 && index < s.advanced_clauses.len() {
        s.advanced_clauses.remove(index);
    } else if let Some(clause) = s.advanced_clauses.get_mut(index) {
        *clause = AdvancedClauseEditor::default();
    }
}

pub(crate) fn advanced_builder_query(s: &State) -> Option<AdvancedSearchQuery> {
    if !s.advanced_builder_open {
        return None;
    }
    let clauses = s
        .advanced_clauses
        .iter()
        .filter_map(|clause| {
            let value = clause.value.text.trim().to_owned();
            let valueless = matches!(
                clause.operator,
                SearchOperator::IsEmpty | SearchOperator::IsNotEmpty
            );
            if value.is_empty() && !valueless {
                None
            } else {
                Some(SearchClause {
                    field: clause.field,
                    operator: clause.operator,
                    value,
                })
            }
        })
        .collect::<Vec<_>>();
    if clauses.is_empty() {
        None
    } else {
        Some(AdvancedSearchQuery {
            join: if s.advanced_join_any {
                SearchJoinMode::Any
            } else {
                SearchJoinMode::All
            },
            clauses,
        })
    }
}

pub(crate) fn toggle_advanced_builder(s: &mut State) {
    s.advanced_builder_open = !s.advanced_builder_open;
    if s.advanced_builder_open && s.advanced_clauses.is_empty() {
        s.advanced_clauses.push(AdvancedClauseEditor::default());
    }
    if s.advanced_builder_open {
        s.selected_saved_search = None;
    }
}

pub(crate) fn save_current_filter_as_search(s: &mut State) {
    let value = s.filter.text.trim().to_owned();
    let builder_query = advanced_builder_query(s);
    if value.is_empty() && builder_query.is_none() {
        s.status = "Enter a quick or advanced query before saving it".to_owned();
        return;
    }
    let mut name = s.saved_search_name.text.trim().to_owned();
    if name.is_empty() {
        name = if builder_query.is_some() {
            "Advanced search".to_owned()
        } else {
            value.chars().take(40).collect()
        };
    }
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| s.saved_searches.first().map(|search| search.library_id))
    {
        Some(library_id) => library_id,
        None => {
            let Ok(store) = Store::open(s.db_path.clone()) else {
                s.status = "Could not open library".to_owned();
                return;
            };
            match store.ensure_library("My Library") {
                Ok(library_id) => library_id,
                Err(_) => {
                    s.status = "Could not create library".to_owned();
                    return;
                }
            }
        }
    };
    let existing = s
        .saved_searches
        .iter()
        .find(|search| search.name == name)
        .map(|search| search.id);
    let search = SavedSearch {
        id: existing.unwrap_or_else(SavedSearchId::new),
        library_id,
        name: name.clone(),
        query: builder_query.unwrap_or(AdvancedSearchQuery {
            join: SearchJoinMode::All,
            clauses: vec![SearchClause {
                field: SearchField::Any,
                operator: SearchOperator::Contains,
                value,
            }],
        }),
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::UpsertSavedSearch {
            search: search.clone(),
        })
        .is_err()
    {
        s.status = "Could not save search".to_owned();
        return;
    }
    if let Some(index) = s
        .saved_searches
        .iter()
        .position(|candidate| candidate.id == search.id)
    {
        s.saved_searches[index] = search;
    } else {
        s.saved_searches.push(search);
    }
    s.saved_searches
        .sort_by_key(|search| search.name.to_lowercase());
    s.selected_saved_search = s
        .saved_searches
        .iter()
        .position(|candidate| candidate.name == name);
    s.selected_collection = None;
    s.selected_workspace = None;
    s.saved_search_name = TextEdit::default();
    s.sidebar_panel = None;
    s.status = format!("Saved search {name}");
}

pub(crate) fn delete_selected_saved_search(s: &mut State) {
    let Some(index) = s.selected_saved_search else {
        s.status = "Select a saved search before deleting".to_owned();
        return;
    };
    let Some(search) = s.saved_searches.get(index).cloned() else {
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::DeleteSavedSearch {
            search_id: search.id,
        })
        .is_err()
    {
        s.status = "Could not delete saved search".to_owned();
        return;
    }
    s.saved_searches.remove(index);
    s.selected_saved_search = None;
    s.sidebar_panel = None;
    s.status = format!("Deleted saved search {}", search.name);
}

pub(crate) fn selected_collection_target_item(s: &State) -> Option<ItemId> {
    let item = s.items.get(s.selected)?;
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        if let Some(link) = s
            .child_links
            .iter()
            .find(|link| link.child_item_id == item.id)
        {
            return Some(link.parent_item_id);
        }
    }
    Some(item.id)
}

pub(crate) fn collection_target_for_item(s: &State, item_id: ItemId) -> ItemId {
    let childish = s.items.iter().any(|item| {
        item.id == item_id
            && matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
            )
    });
    if childish {
        if let Some(link) = s
            .child_links
            .iter()
            .find(|link| link.child_item_id == item_id)
        {
            return link.parent_item_id;
        }
    }
    item_id
}

pub(crate) fn drop_collection_on_collection(
    s: &mut State,
    dragged: CollectionId,
    target_index: usize,
) {
    let Some(target) = s
        .collections
        .get(target_index)
        .map(|collection| collection.id)
    else {
        return;
    };
    if dragged == target {
        return;
    }
    let Some(dragged_index) = s
        .collections
        .iter()
        .position(|collection| collection.id == dragged)
    else {
        return;
    };
    if s.collections[dragged_index].parent_id == Some(target) {
        return;
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::MoveCollection {
                collection_id: dragged,
                parent_id: Some(target),
            },
            "move collection",
        ) {
            s.collections[dragged_index].parent_id = Some(target);
            reload_collection_state(s, &store);
            s.status = "Collection moved".to_owned();
        } else {
            s.status = "Cannot nest a collection in itself or its descendants".to_owned();
        }
    }
}

pub(crate) fn drop_item_on_collection(s: &mut State, item_id: ItemId, collection_index: usize) {
    let Some(collection_id) = s
        .collections
        .get(collection_index)
        .map(|collection| collection.id)
    else {
        return;
    };
    let target = collection_target_for_item(s, item_id);
    if s.collections[collection_index].item_ids.contains(&target) {
        s.status = "Item is already in the collection".to_owned();
        return;
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::MoveItemToCollection {
                item_id: target,
                collection_id,
            },
            "add item to collection",
        ) {
            s.collections[collection_index].item_ids.insert(target);
            s.status = "Added item to collection".to_owned();
        } else {
            s.status = "Could not add item to collection".to_owned();
        }
    }
}

pub(crate) fn drop_child_on_item(s: &mut State, dragged_id: ItemId, target_index: usize) {
    let Some(target) = s.items.get(target_index) else {
        return;
    };
    if matches!(
        target.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        s.status = "Only bibliographic items can adopt children".to_owned();
        return;
    }
    let target_id = target.id;
    if dragged_id == target_id {
        return;
    }
    let Some(dragged) = s.items.iter().find(|item| item.id == dragged_id) else {
        return;
    };
    if !matches!(dragged.kind, ItemKind::Attachment | ItemKind::Note) {
        s.status = "Only attachments and notes can move between items".to_owned();
        return;
    }
    let Some(link_index) = s
        .child_links
        .iter()
        .position(|link| link.child_item_id == dragged_id)
    else {
        s.status = "Only child items can move between parents".to_owned();
        return;
    };
    if s.child_links[link_index].parent_item_id == target_id {
        s.status = "Already attached to this item".to_owned();
        return;
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::ReparentItem {
                item_id: dragged_id,
                parent_item_id: Some(target_id),
            },
            "move child item",
        ) {
            let kind = s.child_links[link_index].kind.clone();
            s.child_links[link_index].parent_item_id = target_id;
            let _ = kind;
            s.expanded_items.insert(target_id);
            persist_expanded_items(s);
            s.status = "Moved item to its new parent".to_owned();
        } else {
            s.status = "Could not move the item".to_owned();
        }
    }
}

pub(crate) fn toggle_selected_collection_membership(s: &mut State) {
    let Some(collection_index) = s.selected_collection else {
        return;
    };
    let Some(collection_id) = s
        .collections
        .get(collection_index)
        .map(|collection| collection.id)
    else {
        return;
    };
    let Some(item_id) = selected_collection_target_item(s) else {
        s.status = "Select an item before changing collection membership".to_owned();
        return;
    };
    let currently_member = s.collections[collection_index].item_ids.contains(&item_id);
    let command = if currently_member {
        studium_core::LibraryCommand::RemoveItemFromCollection {
            item_id,
            collection_id,
        }
    } else {
        studium_core::LibraryCommand::MoveItemToCollection {
            item_id,
            collection_id,
        }
    };
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(s, &mut store, command, "change collection membership") {
            if currently_member {
                s.collections[collection_index].item_ids.remove(&item_id);
                s.status = "Removed item from collection".to_owned();
            } else {
                s.collections[collection_index].item_ids.insert(item_id);
                s.status = "Added item to collection".to_owned();
            }
        }
    }
}

pub(crate) fn create_library_item(s: &mut State) {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| store.ensure_library("My Library").ok())
    {
        Some(library_id) => library_id,
        None => {
            s.status = "Could not create library".to_owned();
            return;
        }
    };
    let mut item = Item::new(library_id, ItemKind::JournalArticle);
    if item.set_field("title", "Untitled").is_err() {
        return;
    }
    let item_id = item.id;
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
    {
        s.status = "Could not create item".to_owned();
        return;
    }
    s.items.insert(0, item);
    s.selected = 0;
    s.selected_workspace = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.refresh_graph_context();
    s.status = format!("Created item {item_id}");
}

pub(crate) fn create_child_note_for_selected(s: &mut State) {
    let Some(parent) = s.items.get(s.selected).cloned() else {
        return;
    };
    if parent.kind == ItemKind::Attachment {
        s.status = "Select a research item or note before creating a child note".to_owned();
        return;
    }
    let mut note_item = Item::new(parent.library_id, ItemKind::Note);
    if note_item.set_field("title", "New note").is_err() {
        return;
    }
    let note = Note {
        id: studium_core::NoteId::new(),
        item_id: note_item.id,
        parent_item_id: Some(parent.id),
        title: "New note".into(),
        html: plaintext_to_html(""),
        plain_text: String::new(),
    };
    let note_item_id = note_item.id;
    let parent_id = parent.id;
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item.clone(),
                note,
            })
            .is_err()
        {
            s.status = "Could not create note".to_owned();
            return;
        }
    } else {
        s.status = "Could not open library".to_owned();
        return;
    }
    s.child_links.push(ChildItemLink {
        child_item_id: note_item_id,
        parent_item_id: parent_id,
        kind: studium_core::ChildItemKind::Note,
    });
    s.expanded_items.insert(parent_id);
    persist_expanded_items(s);
    s.note_texts.insert(note_item_id, String::new());
    s.items.push(note_item);
    s.selected = s.items.len() - 1;
    s.selected_workspace = None;
    s.selected_collection = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.refresh_graph_context();
    s.status = "Created child note".to_owned();
}

pub(crate) fn effective_selection(s: &State) -> BTreeSet<ItemId> {
    if s.selection.is_empty() {
        s.items
            .get(s.selected)
            .map(|item| item.id)
            .into_iter()
            .collect()
    } else {
        s.selection.clone()
    }
}

pub(crate) fn handle_item_row_press(s: &mut State, item_index: usize, mods: rune::Mods) {
    let Some(item_id) = s.items.get(item_index).map(|item| item.id) else {
        return;
    };
    if mods.cmd {
        if s.selection.is_empty() {
            if let Some(anchor) = s.items.get(s.selected).map(|item| item.id) {
                s.selection.insert(anchor);
            }
        }
        if !s.selection.remove(&item_id) {
            s.selection.insert(item_id);
        }
        if s.selection.len() == 1 {
            s.selection.clear();
        }
    } else if mods.shift {
        if s.selection_pivot.is_none() {
            s.selection_pivot = Some(s.selected);
        }
        let rows = library_visible_rows(s);
        let anchor_pos = rows.iter().position(|row| row.item_index == s.selected);
        let target_pos = rows.iter().position(|row| row.item_index == item_index);
        if let (Some(anchor_pos), Some(target_pos)) = (anchor_pos, target_pos) {
            let (lo, hi) = if anchor_pos <= target_pos {
                (anchor_pos, target_pos)
            } else {
                (target_pos, anchor_pos)
            };
            s.selection = rows[lo..=hi]
                .iter()
                .filter_map(|row| s.items.get(row.item_index))
                .map(|item| item.id)
                .collect();
        }
    } else {
        s.selection.clear();
        s.selection_pivot = None;
    }
    s.selected = item_index;
    s.refresh_graph_context();
}

pub(crate) fn trash_selected_item(s: &mut State) {
    let targets = effective_selection(s);
    if targets.is_empty() {
        return;
    }
    let mut trashed = 0;
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        let mut inverses = Vec::new();
        for item_id in &targets {
            let command = studium_core::LibraryCommand::TrashItem { item_id: *item_id };
            if store.apply(command.clone()).is_ok() {
                if let Some(mut inversion) = invert_command(&store, &command) {
                    // inversion captured after apply mirrors pre-trash state for restore
                    inverses.append(&mut inversion);
                }
                if let Some(index) = s.items.iter().position(|item| item.id == *item_id) {
                    s.items[index].deleted = true;
                    s.items[index].modified_at = studium_core::time::now_iso8601();
                }
                trashed += 1;
            }
        }
        if trashed > 0 {
            s.undo_stack.push(UndoEntry {
                label: if trashed == 1 {
                    "item trashing".to_owned()
                } else {
                    format!("trashing {trashed} items")
                },
                inverses,
            });
            s.redo_stack.clear();
        }
    }
    if trashed > 0 {
        s.selection.clear();
        s.selected = s.selected.saturating_sub(1);
        s.refresh_graph_context();
        s.status = if trashed == 1 {
            "Moved item to trash".to_owned()
        } else {
            format!("Moved {trashed} items to trash")
        };
    }
}

pub(crate) fn descendant_item_ids(links: &[ChildItemLink], root: ItemId) -> BTreeSet<ItemId> {
    let mut descendants = BTreeSet::from([root]);
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for link in links.iter().filter(|link| link.parent_item_id == parent) {
            if descendants.insert(link.child_item_id) {
                frontier.push(link.child_item_id);
            }
        }
    }
    descendants
}

pub(crate) fn empty_trash(s: &mut State) {
    if s.special_view != Some(LibrarySpecialView::Trash) {
        s.status = "Empty Trash is only available in the trash view".to_owned();
        return;
    }
    if !s.empty_trash_armed {
        s.empty_trash_armed = true;
        s.status = "Click Empty Trash again to permanently delete every trashed item".to_owned();
        return;
    }
    s.empty_trash_armed = false;
    let child_ids = s
        .child_links
        .iter()
        .map(|link| link.child_item_id)
        .collect::<BTreeSet<_>>();
    let roots = s
        .items
        .iter()
        .filter(|item| item.deleted && !child_ids.contains(&item.id))
        .map(|item| item.id)
        .collect::<Vec<_>>();
    if roots.is_empty() {
        s.status = "Trash is already empty".to_owned();
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let mut descendants = BTreeSet::new();
    let mut failures = 0;
    for root in &roots {
        if store
            .apply(studium_core::LibraryCommand::DeleteItemPermanently { item_id: *root })
            .is_ok()
        {
            descendants.extend(descendant_item_ids(&s.child_links, *root));
        } else {
            failures += 1;
        }
    }
    s.items.retain(|item| !descendants.contains(&item.id));
    s.child_links
        .retain(|link| !descendants.contains(&link.child_item_id));
    s.note_texts.retain(|id, _| !descendants.contains(id));
    s.reader_tabs.retain(|id| !descendants.contains(id));
    s.parked_readers.retain(|id, _| !descendants.contains(id));
    if s.reader
        .as_ref()
        .is_some_and(|reader| descendants.contains(&reader.attachment_item_id))
    {
        s.reader = None;
    }
    s.selected = 0;
    s.refresh_graph_context();
    if failures == 0 {
        s.status = format!(
            "Emptied trash ({} item(s) permanently deleted)",
            descendants.len()
        );
    } else {
        s.status = format!("Emptied trash with {failures} failure(s)");
    }
}

pub(crate) fn delete_selected_item_permanently(s: &mut State) {
    if s.special_view != Some(LibrarySpecialView::Trash) {
        s.status = "Permanent deletion is only available in Trash".to_owned();
        return;
    }
    let Some(item) = s.items.get(s.selected).cloned() else {
        return;
    };
    if !item.deleted {
        s.status = "Only trashed items can be deleted permanently".to_owned();
        return;
    }
    let descendants = descendant_item_ids(&s.child_links, item.id);
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::DeleteItemPermanently { item_id: item.id })
        .is_err()
    {
        s.status = "Could not permanently delete item".to_owned();
        return;
    }
    s.items.retain(|item| !descendants.contains(&item.id));
    s.child_links
        .retain(|link| !descendants.contains(&link.child_item_id));
    s.note_texts.retain(|id, _| !descendants.contains(id));
    s.selected = 0;
    s.reader_tabs.retain(|id| !descendants.contains(id));
    s.parked_readers.retain(|id, _| !descendants.contains(id));
    s.reader = None;
    s.refresh_graph_context();
    s.status = format!("Permanently deleted {} item(s)", descendants.len());
}

pub(crate) fn restore_selected_item(s: &mut State) {
    let Some(item_index) = s
        .items
        .get(s.selected)
        .map(|item| item.id)
        .and_then(|item_id| s.items.iter().position(|item| item.id == item_id))
    else {
        return;
    };
    let item_id = s.items[item_index].id;
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if !apply_undoable(
        s,
        &mut store,
        studium_core::LibraryCommand::RestoreItem { item_id },
        "item restoration",
    ) {
        s.status = "Could not restore item".to_owned();
        return;
    }
    s.items[item_index].deleted = false;
    s.items[item_index].modified_at = studium_core::time::now_iso8601();
    s.selected = s.selected.saturating_sub(1);
    s.refresh_graph_context();
    s.status = "Restored item from trash".to_owned();
}

pub(crate) fn request_library_export(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: "Export library".into(),
        file_name: Some("library.bib".into()),
        confirm_label: Some("Export".into()),
        ..Default::default()
    }
    .filter("BibTeX", &["bib"])
    .filter("CSL JSON", &["json"])
    .filter("RIS", &["ris"]);
    tx.save_file_with_filter(options, |s: &mut State, result, _| match result {
        Ok(Some(choice)) => {
            export_library_to_path(s, &choice.path, choice.filter_index.unwrap_or(0))
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open export picker: {error}");
        }
    });
}

pub(crate) fn request_pdf_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: "Import PDF".into(),
        ..Default::default()
    }
    .filter("PDF", &["pdf"]);
    tx.open_files(options, |s: &mut State, result, _| match result {
        Ok(Some(paths)) => {
            request_pdf_imports(s, paths);
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open PDF picker: {error}");
        }
    });
}

pub(crate) fn request_folder_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: tr("Import Folder…").into(),
        ..Default::default()
    };
    tx.open_folder(options, |s: &mut State, result, _| match result {
        Ok(Some(choice)) => {
            let mut pdfs = Vec::new();
            collect_pdfs(&choice, &mut pdfs, 0);
            if pdfs.is_empty() {
                s.status = "No PDFs found in the selected folder".to_owned();
            } else {
                request_pdf_imports(s, pdfs);
            }
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open folder picker: {error}");
        }
    });
}

pub(crate) fn collect_pdfs(dir: &std::path::Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 || out.len() >= 2000 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_pdfs(&path, out, depth + 1);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            out.push(path);
        }
    }
}

pub(crate) fn export_library_to_path(s: &mut State, path: &std::path::Path, format_index: usize) {
    let selection = effective_selection(s);
    let scoped = !s.selection.is_empty();
    let items = s
        .items
        .iter()
        .filter(|item| {
            !item.deleted
                && !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
                && (!scoped || selection.contains(&item.id))
        })
        .cloned()
        .collect::<Vec<_>>();
    let (format_name, rendered) = match format_index {
        1 => ("CSL JSON", export_csl_json(&items)),
        2 => ("RIS", export_ris(&items)),
        _ => ("BibTeX", Ok(export_bibtex(&items))),
    };
    let output = match rendered {
        Ok(output) => output,
        Err(error) => {
            s.status = format!("Could not export {format_name}: {error}");
            return;
        }
    };
    match std::fs::write(path, output) {
        Ok(()) => {
            s.status = format!(
                "Exported {} items as {format_name} to {}",
                items.len(),
                path.display()
            );
        }
        Err(error) => {
            s.status = format!("Could not write export: {error}");
        }
    }
}

pub(crate) fn advanced_search_panel(s: &State, design: &Design) -> El {
    let p = design.palette;
    let text_color = p.ink;
    let secondary = p.supporting;
    let fill = p.quiet;
    let border = p.rule;
    let accent = p.action;
    let mut panel = col()
        .key("advanced-search-panel")
        .w_full()
        .gap(5.0)
        .px(10.0)
        .py(8.0)
        .fill(fill)
        .border(1.0, border)
        .child(
            row()
                .key("advanced-search-controls")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(tr("Advanced search"))
                        .font(design.caption())
                        .color(secondary)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("advanced-join-toggle")
                        .role("button")
                        .label(tr("Toggle boolean join mode"))
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(accent.alpha(0.14))
                        .on_press(|s: &mut State| s.advanced_join_any = !s.advanced_join_any)
                        .child(
                            text(if s.advanced_join_any {
                                "Match any"
                            } else {
                                "Match all"
                            })
                            .font(design.caption())
                            .color(text_color),
                        ),
                )
                .child(
                    row()
                        .key("advanced-add-clause")
                        .role("button")
                        .label(tr("Add search clause"))
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(accent.alpha(0.14))
                        .on_press(|s: &mut State| add_advanced_clause(s))
                        .child(text(tr("Add")).font(design.caption()).color(text_color)),
                )
                .child(
                    row()
                        .key("advanced-close")
                        .role("button")
                        .label(tr("Close advanced search"))
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(|s: &mut State| toggle_advanced_builder(s))
                        .child(text(tr("Close")).font(design.caption()).color(secondary)),
                ),
        );
    for (index, clause) in s.advanced_clauses.iter().enumerate() {
        panel = panel.child(
            row()
                .key(format!("advanced-clause-{index}"))
                .w_full()
                .gap(5.0)
                .center_y()
                .child(
                    row()
                        .key(format!("advanced-field-{index}"))
                        .role("button")
                        .label(tr("Cycle advanced search field"))
                        .w(88.0)
                        .h(26.0)
                        .px(6.0)
                        .center_y()
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_press(move |s: &mut State| {
                            s.advanced_picker_open = match s.advanced_picker_open {
                                Some((open_index, false)) if open_index == index => None,
                                _ => Some((index, false)),
                            };
                        })
                        .child(
                            text(search_field_label(clause.field))
                                .font(design.caption())
                                .color(text_color),
                        ),
                )
                .child(
                    row()
                        .key(format!("advanced-operator-{index}"))
                        .role("button")
                        .label(tr("Cycle advanced search operator"))
                        .w(92.0)
                        .h(26.0)
                        .px(6.0)
                        .center_y()
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_press(move |s: &mut State| {
                            s.advanced_picker_open = match s.advanced_picker_open {
                                Some((open_index, true)) if open_index == index => None,
                                _ => Some((index, true)),
                            };
                        })
                        .child(
                            text(search_operator_label(clause.operator))
                                .font(design.caption())
                                .color(text_color),
                        ),
                )
                .child(
                    text_input(&clause.value, design.body())
                        .key(format!("advanced-value-{index}"))
                        .label(tr("Advanced search value"))
                        .placeholder("value", secondary)
                        .single_line()
                        .color(text_color)
                        .grow(1.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_edit(move |s: &mut State| {
                            if s.advanced_clauses.is_empty() {
                                s.advanced_clauses.push(AdvancedClauseEditor::default());
                            }
                            let index = index.min(s.advanced_clauses.len() - 1);
                            &mut s.advanced_clauses[index].value
                        }),
                )
                .child(
                    row()
                        .key(format!("advanced-remove-{index}"))
                        .role("button")
                        .label(tr("Remove search clause"))
                        .w(28.0)
                        .h(26.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(move |s: &mut State| remove_advanced_clause(s, index))
                        .child(text("×").font(design.caption()).color(secondary)),
                ),
        );
        if let Some((open_index, is_operator)) = s.advanced_picker_open {
            if open_index == index {
                let mut dropdown = col()
                    .key(format!("advanced-dropdown-{index}"))
                    .w_full()
                    .gap(1.0)
                    .px(4.0);
                if is_operator {
                    for (option_index, operator) in ADVANCED_OPERATORS.iter().enumerate() {
                        let selected = clause.operator == *operator;
                        dropdown = dropdown.child(
                            row()
                                .key(format!("advanced-operator-option-{index}-{option_index}"))
                                .role("button")
                                .label(format!("Use operator {}", search_operator_label(*operator)))
                                .w_full()
                                .h(24.0)
                                .px(8.0)
                                .center_y()
                                .radius(radius::SM)
                                .fill(if selected {
                                    accent.alpha(0.18)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .on_press(move |s: &mut State| {
                                    if let Some(clause) = s.advanced_clauses.get_mut(index) {
                                        clause.operator = *operator;
                                    }
                                    s.advanced_picker_open = None;
                                })
                                .child(
                                    text(search_operator_label(*operator))
                                        .font(design.caption())
                                        .color(if selected { text_color } else { secondary }),
                                ),
                        );
                    }
                } else {
                    for (option_index, field) in ADVANCED_FIELDS.iter().enumerate() {
                        let selected = clause.field == *field;
                        dropdown = dropdown.child(
                            row()
                                .key(format!("advanced-field-option-{index}-{option_index}"))
                                .role("button")
                                .label(format!("Use field {}", search_field_label(*field)))
                                .w_full()
                                .h(24.0)
                                .px(8.0)
                                .center_y()
                                .radius(radius::SM)
                                .fill(if selected {
                                    accent.alpha(0.18)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .on_press(move |s: &mut State| {
                                    if let Some(clause) = s.advanced_clauses.get_mut(index) {
                                        clause.field = *field;
                                    }
                                    s.advanced_picker_open = None;
                                })
                                .child(
                                    text(search_field_label(*field))
                                        .font(design.caption())
                                        .color(if selected { text_color } else { secondary }),
                                ),
                        );
                    }
                }
                panel = panel.child(dropdown);
            }
        }
    }
    panel
}
