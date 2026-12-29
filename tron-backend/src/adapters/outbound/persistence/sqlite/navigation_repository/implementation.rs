impl NavigationRepository for SqliteNavigationRepositorySql<'_> {
    fn next_id(&mut self) -> Result<i64, NavigationError> {
        self.connection
            .query_row(
                "SELECT COALESCE(MAX(id), 734500000000000000) FROM (
                 SELECT id FROM navigation_domains
                 UNION ALL SELECT id FROM navigation_domain_translations
                 UNION ALL SELECT id FROM navigation_menus
                 UNION ALL SELECT id FROM navigation_menu_translations
                 UNION ALL SELECT id FROM navigation_menu_trees
                 UNION ALL SELECT id FROM navigation_menu_tree_translations
                 UNION ALL SELECT id FROM navigation_menu_tree_items
             )",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|value| value + 1)
            .map_err(storage_error)
    }

    fn list_domains(&mut self) -> Result<Vec<NavigationDomain>, NavigationError> {
        self.all_domains()
    }

    fn get_domain(&mut self, domain_code: &str) -> Result<NavigationDomain, NavigationError> {
        self.all_domains()?
            .into_iter()
            .find(|domain| domain.domain_code == domain_code)
            .ok_or(NavigationError::DomainNotFound)
    }

    fn save_domain(&mut self, domain: &NavigationDomain) -> Result<(), NavigationError> {
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        if domain.is_default {
            tx.execute(
                "UPDATE navigation_domains SET is_default = 0 WHERE domain_code <> ?1",
                [&domain.domain_code],
            )
            .map_err(storage_error)?;
        }
        tx.execute(
            "INSERT INTO navigation_domains (id, domain_code, built_in, enabled, is_default, position, main_agent_prompt_mode, main_agent_prompt, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(domain_code) DO UPDATE SET enabled = excluded.enabled, is_default = excluded.is_default,
                 position = excluded.position, main_agent_prompt_mode = excluded.main_agent_prompt_mode,
                 main_agent_prompt = excluded.main_agent_prompt, updated_at = excluded.updated_at",
            params![
                domain.id.value(),
                domain.domain_code,
                i64::from(domain.built_in),
                i64::from(domain.enabled),
                i64::from(domain.is_default),
                domain.position,
                domain.main_agent_prompt_mode.as_storage(),
                domain.main_agent_prompt,
                domain.created_at,
                domain.updated_at
            ],
        ).map_err(storage_error)?;
        let domain_id: i64 = tx
            .query_row(
                "SELECT id FROM navigation_domains WHERE domain_code = ?1",
                [&domain.domain_code],
                |row| row.get(0),
            )
            .map_err(storage_error)?;
        tx.execute(
            "INSERT INTO navigation_menu_trees (id, tree_code, tree_type, domain_id, built_in, enabled, created_at, updated_at)
             VALUES (?1, ?2, 'Domain', ?1, ?3, ?4, ?5, ?6)
             ON CONFLICT(domain_id) DO UPDATE SET tree_code = excluded.tree_code,
                 built_in = excluded.built_in, enabled = excluded.enabled, updated_at = excluded.updated_at",
            params![
                domain_id,
                domain.domain_code,
                i64::from(domain.built_in),
                i64::from(domain.enabled),
                domain.created_at,
                domain.updated_at,
            ],
        )
        .map_err(storage_error)?;
        tx.execute(
            "DELETE FROM navigation_domain_translations WHERE domain_id = ?1",
            [domain_id],
        )
        .map_err(storage_error)?;
        let first_id = Self::next_id_tx(&tx)?;
        for (offset, (locale, name, description)) in [
            ("zh-CN", &domain.name.zh_cn, &domain.description.zh_cn),
            ("en-US", &domain.name.en_us, &domain.description.en_us),
        ]
        .into_iter()
        .enumerate()
        {
            let id = first_id + offset as i64;
            tx.execute("INSERT INTO navigation_domain_translations (id, domain_id, locale, name, description) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, domain_id, locale, name, description]).map_err(storage_error)?;
        }
        tx.commit().map_err(storage_error)
    }

    fn delete_domain(&mut self, domain_code: &str) -> Result<(), NavigationError> {
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        let domain_id: Option<i64> = tx
            .query_row("SELECT id FROM navigation_domains WHERE domain_code = ?1", [domain_code], |row| row.get(0))
            .optional()
            .map_err(storage_error)?;
        let Some(domain_id) = domain_id else {
            return Err(NavigationError::DomainNotFound);
        };
        // 旧物理外键的显式级联：菜单项与树翻译 → 树 → 领域翻译 → 领域，子表先于父表删除。
        tx.execute("DELETE FROM navigation_menu_tree_items WHERE tree_id IN (SELECT id FROM navigation_menu_trees WHERE domain_id = ?1)", [domain_id]).map_err(storage_error)?;
        tx.execute("DELETE FROM navigation_menu_tree_translations WHERE tree_id IN (SELECT id FROM navigation_menu_trees WHERE domain_id = ?1)", [domain_id]).map_err(storage_error)?;
        tx.execute("DELETE FROM navigation_menu_trees WHERE domain_id = ?1", [domain_id]).map_err(storage_error)?;
        tx.execute("DELETE FROM navigation_domain_translations WHERE domain_id = ?1", [domain_id]).map_err(storage_error)?;
        tx.execute("DELETE FROM navigation_domains WHERE id = ?1", [domain_id]).map_err(storage_error)?;
        tx.commit().map_err(storage_error)
    }

    fn list_menu_trees(&mut self) -> Result<Vec<NavigationMenuTree>, NavigationError> {
        self.all_menu_trees()
    }

    fn get_menu_tree(&mut self, tree_code: &str) -> Result<NavigationMenuTree, NavigationError> {
        self.all_menu_trees()?
            .into_iter()
            .find(|tree| tree.tree_code == tree_code)
            .ok_or(NavigationError::ItemNotFound)
    }

    fn update_menu_tree_pinned_top_count(
        &mut self,
        tree_code: &str,
        pinned_top_count: i64,
    ) -> Result<NavigationMenuTree, NavigationError> {
        let updated_at = chrono::Utc::now().to_rfc3339();
        let changed = self
            .connection
            .execute(
                "UPDATE navigation_menu_trees SET pinned_top_count = ?1, updated_at = ?2 WHERE tree_code = ?3",
                params![pinned_top_count, updated_at, tree_code],
            )
            .map_err(storage_error)?;
        if changed == 0 {
            return Err(NavigationError::ItemNotFound);
        }
        self.get_menu_tree(tree_code)
    }

    fn list_menus(
        &mut self,
        query: &MenuQuery,
    ) -> Result<NavigationPage<NavigationMenu>, NavigationError> {
        let inactive = availability::inactive_codes(self.connection, "Menu")?;
        let mut records = self
            .all_menus()?
            .into_iter()
            .filter(|menu| {
                if inactive.contains(&menu.menu_code) { return false; }
                let keyword_match = query.keyword.trim().is_empty()
                    || menu.menu_code.contains(&query.keyword.to_ascii_uppercase())
                    || menu.translations.zh_cn.contains(&query.keyword)
                    || menu
                        .translations
                        .en_us
                        .to_ascii_lowercase()
                        .contains(&query.keyword.to_ascii_lowercase());
                keyword_match
                    && query.source.is_none_or(|source| menu.source == source)
                    && query.menu_type.is_none_or(|kind| menu.menu_type == kind)
                    && query.enabled.is_none_or(|enabled| menu.enabled == enabled)
            })
            .collect::<Vec<_>>();
        let total = records.len() as i64;
        let start = ((query.current - 1) * query.size) as usize;
        records = records
            .into_iter()
            .skip(start)
            .take(query.size as usize)
            .collect();
        Ok(NavigationPage {
            current: query.current,
            size: query.size,
            total,
            records,
        })
    }

    fn get_menu(&mut self, menu_code: &str) -> Result<NavigationMenu, NavigationError> {
        self.all_menus()?
            .into_iter()
            .find(|menu| menu.menu_code == menu_code)
            .ok_or(NavigationError::MenuNotFound)
    }

    fn save_menu(&mut self, menu: &NavigationMenu) -> Result<(), NavigationError> {
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        tx.execute(
            "INSERT INTO navigation_menus (id, menu_code, source, menu_type, page_code, url, icon, description_zh_cn, description_en_us, enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(menu_code) DO UPDATE SET menu_type = excluded.menu_type, page_code = excluded.page_code,
                 url = excluded.url, icon = excluded.icon, description_zh_cn = excluded.description_zh_cn,
                 description_en_us = excluded.description_en_us, enabled = excluded.enabled, updated_at = excluded.updated_at",
            params![menu.id.value(), menu.menu_code, (if menu.source == MenuSource::CapabilityPack { "Custom" } else { menu.source.as_storage() }), menu.menu_type.as_storage(), menu.page_code, menu.url, menu.icon, menu.description.zh_cn, menu.description.en_us, i64::from(menu.enabled), menu.created_at, menu.updated_at],
        ).map_err(|error| if error.sqlite_error().is_some_and(|failure| failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE) { NavigationError::DuplicateMenuCode } else { tracing::error!(%error, "failed to save navigation menu"); NavigationError::StorageFailure })?;
        let menu_id: i64 = tx
            .query_row(
                "SELECT id FROM navigation_menus WHERE menu_code = ?1",
                [&menu.menu_code],
                |row| row.get(0),
            )
            .map_err(storage_error)?;
        tx.execute(
            "DELETE FROM navigation_menu_translations WHERE menu_id = ?1",
            [menu_id],
        )
        .map_err(storage_error)?;
        let first_id = Self::next_id_tx(&tx)?;
        for (offset, (locale, label)) in [
            ("zh-CN", &menu.translations.zh_cn),
            ("en-US", &menu.translations.en_us),
        ]
        .into_iter()
        .enumerate()
        {
            let id = first_id + offset as i64;
            tx.execute("INSERT INTO navigation_menu_translations (id, menu_id, locale, label) VALUES (?1, ?2, ?3, ?4)", params![id, menu_id, locale, label]).map_err(storage_error)?;
        }
        tx.commit().map_err(storage_error)
    }

    fn delete_menu(&mut self, menu_code: &str) -> Result<(), NavigationError> {
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        let menu_id: Option<i64> = tx
            .query_row("SELECT id FROM navigation_menus WHERE menu_code = ?1", [menu_code], |row| row.get(0))
            .optional()
            .map_err(storage_error)?;
        let Some(menu_id) = menu_id else {
            return Err(NavigationError::MenuNotFound);
        };
        // 旧外键 `navigation_menu_tree_items.menu_id → navigation_menus(id) ON DELETE RESTRICT`
        // 已拆除：被任意菜单树引用的菜单必须拒绝删除，而不是留下悬空节点。
        let in_use: bool = tx
            .query_row("SELECT EXISTS(SELECT 1 FROM navigation_menu_tree_items WHERE menu_id = ?1)", [menu_id], |row| row.get::<_, i64>(0))
            .map(|value| value == 1)
            .map_err(storage_error)?;
        if in_use {
            return Err(NavigationError::MenuInUse);
        }
        tx.execute("DELETE FROM navigation_menu_translations WHERE menu_id = ?1", [menu_id]).map_err(storage_error)?;
        tx.execute("DELETE FROM navigation_menus WHERE id = ?1", [menu_id]).map_err(storage_error)?;
        tx.commit().map_err(storage_error)
    }

    fn menu_usage_count(&mut self, menu_code: &str) -> Result<i64, NavigationError> {
        self.connection.query_row("SELECT COUNT(*) FROM navigation_menu_tree_items i JOIN navigation_menus m ON m.id = i.menu_id WHERE m.menu_code = ?1", [menu_code], |row| row.get(0)).map_err(storage_error)
    }

    fn menu_has_children(&mut self, menu_code: &str) -> Result<bool, NavigationError> {
        self.connection.query_row("SELECT EXISTS(SELECT 1 FROM navigation_menu_tree_items child JOIN navigation_menu_tree_items parent ON parent.id = child.parent_item_id JOIN navigation_menus m ON m.id = parent.menu_id WHERE m.menu_code = ?1)", [menu_code], |row| row.get::<_, i64>(0)).map(|value| value == 1).map_err(storage_error)
    }

    fn list_items(
        &mut self,
        domain_code: &str,
    ) -> Result<Vec<NavigationTreeItem>, NavigationError> {
        self.tree_id(domain_code)?;
        self.load_items(domain_code)
    }

    fn add_item(
        &mut self,
        domain_code: &str,
        item: &NavigationTreeItem,
    ) -> Result<(), NavigationError> {
        let tree_id = self.tree_id(domain_code)?;
        let parent_id = self.parent_item_id(tree_id, item.parent_menu_code.as_deref())?;
        let existing = self.load_items(domain_code)?;
        let mut assignments = ordered_assignments_for_insert(
            &existing,
            item.id.value(),
            item.parent_menu_code.as_deref(),
            item.position,
            parent_id,
        );
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        move_positions_out_of_way(&tx, tree_id)?;
        tx.execute("INSERT INTO navigation_menu_tree_items (id, tree_id, menu_id, parent_item_id, position, child_display) SELECT ?1, ?2, id, ?3, ?4, ?5 FROM navigation_menus WHERE menu_code = ?6", params![item.id.value(), tree_id, parent_id, 2 * POSITION_WORK_OFFSET, item.child_display.as_storage(), item.menu.menu_code]).map_err(|error| if error.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) { NavigationError::DuplicateDomainItem } else { NavigationError::StorageFailure })?;
        apply_position_assignments(&tx, tree_id, &mut assignments)?;
        tx.commit().map_err(storage_error)
    }

    fn update_item(
        &mut self,
        domain_code: &str,
        menu_code: &str,
        command: &UpdateMenuItemCommand,
    ) -> Result<(), NavigationError> {
        let tree_id = self.tree_id(domain_code)?;
        let parent_id = self.parent_item_id(tree_id, command.parent_menu_code.as_deref())?;
        let items = self.load_items(domain_code)?;
        let item = items
            .iter()
            .find(|item| item.menu.menu_code == menu_code)
            .ok_or(NavigationError::ItemNotFound)?;
        let item_id = item.id.value();
        let mut assignments = ordered_assignments_for_move(
            &items,
            menu_code,
            command.parent_menu_code.as_deref(),
            command.position,
            parent_id,
        );
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        move_positions_out_of_way(&tx, tree_id)?;
        let child_display = command.child_display.unwrap_or(item.child_display);
        tx.execute("UPDATE navigation_menu_tree_items SET parent_item_id = ?2, position = ?3, child_display = ?4 WHERE id = ?1", params![item_id, parent_id, 2 * POSITION_WORK_OFFSET, child_display.as_storage()]).map_err(storage_error)?;
        apply_position_assignments(&tx, tree_id, &mut assignments)?;
        tx.commit().map_err(storage_error)
    }

    fn remove_item(&mut self, domain_code: &str, menu_code: &str) -> Result<(), NavigationError> {
        let tree_id = self.tree_id(domain_code)?;
        let item_id: i64 = self.connection.query_row("SELECT i.id FROM navigation_menu_tree_items i JOIN navigation_menus m ON m.id = i.menu_id WHERE i.tree_id = ?1 AND m.menu_code = ?2", params![tree_id, menu_code], |row| row.get(0)).optional().map_err(storage_error)?.ok_or(NavigationError::ItemNotFound)?;
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        // 旧外键 `navigation_menu_tree_items.parent_item_id → navigation_menu_tree_items(id) ON DELETE RESTRICT`
        // 已拆除：仍有子项的节点不能删除，否则子项会悬空。
        let has_children: bool = tx
            .query_row("SELECT EXISTS(SELECT 1 FROM navigation_menu_tree_items WHERE parent_item_id = ?1)", [item_id], |row| row.get::<_, i64>(0))
            .map(|value| value == 1)
            .map_err(storage_error)?;
        if has_children {
            return Err(NavigationError::NonLeafItem);
        }
        tx.execute(
            "DELETE FROM navigation_menu_tree_items WHERE id = ?1",
            [item_id],
        )
        .map_err(storage_error)?;
        Self::normalize_tree_positions(&tx, tree_id)?;
        tx.commit().map_err(storage_error)
    }

    fn copy_tree(
        &mut self,
        target_domain_code: &str,
        command: &CopyMenuTreeCommand,
    ) -> Result<(), NavigationError> {
        let source = availability::visible_items(self.connection, self.load_items(&command.source_domain_code)?)?;
        let target_domain_id = self.tree_id(target_domain_code)?;
        let target = self.load_items(target_domain_code)?;
        let target_parent_id =
            self.parent_item_id(target_domain_id, command.target_parent_menu_code.as_deref())?;
        let selected = selected_codes(&source, command.source_menu_code.as_deref())?;
        let selected_set = selected.iter().cloned().collect::<BTreeSet<_>>();
        let mut roots = source
            .iter()
            .filter(|item| {
                selected_set.contains(&item.menu.menu_code)
                    && item
                        .parent_menu_code
                        .as_deref()
                        .is_none_or(|parent| !selected_set.contains(parent))
            })
            .collect::<Vec<_>>();
        roots.sort_by_key(|item| item.position);
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        move_positions_out_of_way(&tx, target_domain_id)?;
        let next_id = Self::next_id_tx(&tx)?;
        struct Copier<'a, 'b> {
            tx: &'a crate::adapters::outbound::persistence::sqlite::framework_storage::BusinessTransaction<'b>,
            source: &'a [NavigationTreeItem],
            selected: &'a BTreeSet<String>,
            target_parent_id: Option<i64>,
            target_domain_code: &'a str,
            mapped: BTreeMap<String, i64>,
            next_id: i64,
        }
        impl Copier<'_, '_> {
            fn visit(
                &mut self,
                item: &NavigationTreeItem,
                root_position: i64,
            ) -> Result<(), NavigationError> {
                let parent_id = item
                    .parent_menu_code
                    .as_deref()
                    .and_then(|parent| self.mapped.get(parent).copied())
                    .or(self.target_parent_id);
                let position = if item
                    .parent_menu_code
                    .as_deref()
                    .is_none_or(|parent| !self.selected.contains(parent))
                {
                    2000000 + root_position
                } else {
                    2000000 + item.position
                };
                let id = self.next_id;
                self.next_id += 1;
                self.tx.execute("INSERT INTO navigation_menu_tree_items (id, tree_id, menu_id, parent_item_id, position, child_display) SELECT ?1, (SELECT id FROM navigation_menu_trees WHERE tree_code = ?2), m.id, ?3, ?4, ?5 FROM navigation_menus m WHERE m.menu_code = ?6", params![id, self.target_domain_code, parent_id, position, item.child_display.as_storage(), item.menu.menu_code]).map_err(storage_error)?;
                self.mapped.insert(item.menu.menu_code.clone(), id);
                let mut children = self
                    .source
                    .iter()
                    .filter(|child| {
                        child.parent_menu_code.as_deref() == Some(item.menu.menu_code.as_str())
                            && self.selected.contains(&child.menu.menu_code)
                    })
                    .collect::<Vec<_>>();
                children.sort_by_key(|child| child.position);
                for child in children {
                    self.visit(child, root_position)?;
                }
                Ok(())
            }
        }
        let mut copier = Copier {
            tx: &tx,
            source: &source,
            selected: &selected_set,
            target_parent_id,
            target_domain_code,
            mapped: BTreeMap::new(),
            next_id,
        };
        for (index, root) in roots.iter().enumerate() {
            copier.visit(root, command.position + index as i64)?;
        }
        let mapped = copier.mapped;
        let assignments = copy_position_assignments(
            &target,
            &source,
            &selected_set,
            &mapped,
            target_parent_id,
            command.position,
        );
        let mut assignments = assignments;
        apply_position_assignments(&tx, target_domain_id, &mut assignments)?;
        tx.commit().map_err(storage_error)
    }

    fn restore_default_menu_trees(
        &mut self,
        items: &[DefaultNavigationMenuTreeItem],
    ) -> Result<i64, NavigationError> {
        use crate::adapters::outbound::persistence::sqlite::in_lists::InList;
        let tree_codes = items
            .iter()
            .map(|item| item.domain_code)
            .collect::<BTreeSet<_>>();
        if tree_codes.is_empty() {
            return Ok(0);
        }
        let selected = InList::new(1, tree_codes.iter().copied());
        let tx = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        let tree_ids = {
            let mut q = tx
                .prepare(&format!(
                    "SELECT tree_code,id FROM navigation_menu_trees WHERE tree_code IN ({})",
                    selected.placeholders()
                ))
                .map_err(storage_error)?;
            q.query_map(selected.params(), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(storage_error)?
            .collect::<Result<BTreeMap<_, _>, _>>()
            .map_err(storage_error)?
        };
        if tree_ids.len() != tree_codes.len() {
            return Err(NavigationError::ItemNotFound);
        }
        let menus = {
            let codes = items.iter().map(|item| item.menu_code).collect::<Vec<_>>();
            let codes = InList::new(1, codes.iter().copied());
            let mut q = tx
                .prepare(&format!(
                    "SELECT menu_code,id FROM navigation_menus WHERE menu_code IN ({})",
                    codes.placeholders()
                ))
                .map_err(storage_error)?;
            q.query_map(codes.params(), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(storage_error)?
            .collect::<Result<BTreeMap<_, _>, _>>()
            .map_err(storage_error)?
        };
        let mut existing = {
            let mut q = tx.prepare(&format!("SELECT i.tree_id,m.menu_code,i.id FROM navigation_menu_tree_items i JOIN navigation_menus m ON m.id=i.menu_id JOIN navigation_menu_trees t ON t.id=i.tree_id WHERE t.tree_code IN ({})",selected.placeholders())).map_err(storage_error)?;
            q.query_map(selected.params(), |r| {
                Ok((
                    (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(storage_error)?
            .collect::<Result<BTreeMap<_, _>, _>>()
            .map_err(storage_error)?
        };
        for domain_id in tree_ids.values() {
            move_positions_out_of_way(&tx, *domain_id)?;
        }

        let mut next_id = Self::next_id_tx(&tx)?;
        let mut restored_item_count = 0;
        for item in items {
            let domain_id = tree_ids
                .get(item.domain_code)
                .copied()
                .ok_or(NavigationError::DomainNotFound)?;
            if existing.contains_key(&(domain_id, item.menu_code.to_owned())) {
                continue;
            }
            let parent_item_id = item
                .parent_menu_code
                .map(|parent| {
                    existing
                        .get(&(domain_id, parent.to_owned()))
                        .copied()
                        .ok_or(NavigationError::InvalidParent)
                })
                .transpose()?;
            let menu_id = menus
                .get(item.menu_code)
                .copied()
                .ok_or(NavigationError::MenuNotFound)?;
            tx.execute(
                "INSERT INTO navigation_menu_tree_items
                    (id, tree_id, menu_id, parent_item_id, position, child_display)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    next_id,
                    domain_id,
                    menu_id,
                    parent_item_id,
                    item.position,
                    item.child_display.as_storage(),
                ],
            )
            .map_err(storage_error)?;
            existing.insert((domain_id, item.menu_code.to_owned()), next_id);
            next_id += 1;
            restored_item_count += 1;
        }
        for domain_id in tree_ids.values() {
            Self::normalize_tree_positions(&tx, *domain_id)?;
        }
        tx.commit().map_err(storage_error)?;
        Ok(restored_item_count)
    }
}

fn copy_position_assignments(
    target: &[NavigationTreeItem],
    source: &[NavigationTreeItem],
    selected: &BTreeSet<String>,
    mapped: &BTreeMap<String, i64>,
    target_parent_id: Option<i64>,
    requested_position: i64,
) -> Vec<(i64, Option<i64>, i64)> {
    let mut groups: BTreeMap<Option<i64>, Vec<(i64, i64, bool)>> = BTreeMap::new();
    for item in target {
        groups
            .entry(parent_id_for_code(target, item.parent_menu_code.as_deref()))
            .or_default()
            .push((item.id.value(), item.position, false));
    }

    for item in source
        .iter()
        .filter(|item| selected.contains(&item.menu.menu_code))
    {
        let Some(id) = mapped.get(&item.menu.menu_code).copied() else {
            continue;
        };
        let is_root = item
            .parent_menu_code
            .as_deref()
            .is_none_or(|parent| !selected.contains(parent));
        let parent_id = if is_root {
            target_parent_id
        } else {
            item.parent_menu_code
                .as_deref()
                .and_then(|parent| mapped.get(parent).copied())
        };
        groups
            .entry(parent_id)
            .or_default()
            .push((id, item.position, is_root));
    }

    let mut assignments = Vec::new();
    for (parent_id, entries) in groups {
        let mut existing = entries
            .iter()
            .filter(|(_, _, is_root)| !is_root)
            .map(|(id, position, _)| (*id, *position))
            .collect::<Vec<_>>();
        existing.sort_by_key(|(id, position)| (*position, *id));
        let mut copied_roots = entries
            .iter()
            .filter(|(_, _, is_root)| *is_root)
            .map(|(id, position, _)| (*id, *position))
            .collect::<Vec<_>>();
        copied_roots.sort_by_key(|(_, position)| *position);

        let ordered = if parent_id == target_parent_id && !copied_roots.is_empty() {
            let insert_at = requested_position.clamp(0, existing.len() as i64) as usize;
            let mut ordered = existing;
            for (offset, (id, _)) in copied_roots.into_iter().enumerate() {
                ordered.insert(insert_at + offset, (id, requested_position + offset as i64));
            }
            ordered
        } else {
            let mut ordered = entries
                .into_iter()
                .map(|(id, position, _)| (id, position))
                .collect::<Vec<_>>();
            ordered.sort_by_key(|(id, position)| (*position, *id));
            ordered
        };
        for (position, (id, _)) in ordered.into_iter().enumerate() {
            assignments.push((id, parent_id, position as i64));
        }
    }
    assignments
}

fn selected_codes(
    items: &[NavigationTreeItem],
    root: Option<&str>,
) -> Result<Vec<String>, NavigationError> {
    let mut result = Vec::new();
    fn visit(items: &[NavigationTreeItem], code: &str, result: &mut Vec<String>) {
        result.push(code.to_string());
        let mut children = items
            .iter()
            .filter(|item| item.parent_menu_code.as_deref() == Some(code))
            .collect::<Vec<_>>();
        children.sort_by_key(|item| item.position);
        for child in children {
            visit(items, &child.menu.menu_code, result);
        }
    }
    if let Some(root) = root {
        if !items.iter().any(|item| item.menu.menu_code == root) {
            return Err(NavigationError::ItemNotFound);
        }
        visit(items, root, &mut result);
    } else {
        let mut roots = items
            .iter()
            .filter(|item| item.parent_menu_code.is_none())
            .collect::<Vec<_>>();
        roots.sort_by_key(|item| item.position);
        for root in roots {
            visit(items, &root.menu.menu_code, &mut result);
        }
    }
    Ok(result)
}



fn storage_error(_error: rusqlite::Error) -> NavigationError {
    NavigationError::StorageFailure
}

impl NavigationRepository for SqliteNavigationRepository {
    fn sync_pack(&mut self, pack: &str, manifest: &crate::application::navigation::packs::NavigationContribution, enabled: bool, max_depth: usize, validate_only: bool) -> Result<(), String> {
        self.sync_navigation_pack(pack, manifest, enabled, max_depth, validate_only)
    }
    fn set_pack_enabled(&mut self, pack: &str, enabled: bool) -> Result<(), String> { self.toggle_navigation_pack(pack, enabled) }
    fn remove_pack(&mut self, pack: &str) -> Result<(), String> { self.remove_navigation_pack(pack) }

    fn next_id(&mut self) -> Result<i64, NavigationError> {
        self.connection.call(
            move |connection| SqliteNavigationRepositorySql { connection }.next_id(),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_domains(&mut self) -> Result<Vec<NavigationDomain>, NavigationError> {
        self.connection.call(
            availability::domains,
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn get_domain(&mut self, domain_code: &str) -> Result<NavigationDomain, NavigationError> {
        let domain_code = domain_code.to_owned();
        self.connection.call(
            move |connection| availability::domain(connection, &domain_code),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn save_domain(&mut self, domain: &NavigationDomain) -> Result<(), NavigationError> {
        let domain = domain.to_owned();
        self.connection.call(
            move |connection| SqliteNavigationRepositorySql { connection }.save_domain(&domain),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_domain(&mut self, domain_code: &str) -> Result<(), NavigationError> {
        let domain_code = domain_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }.delete_domain(&domain_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_menu_trees(&mut self) -> Result<Vec<NavigationMenuTree>, NavigationError> {
        self.connection.call(
            availability::trees,
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn get_menu_tree(&mut self, tree_code: &str) -> Result<NavigationMenuTree, NavigationError> {
        let tree_code = tree_code.to_owned();
        self.connection.call(
            move |connection| {
                availability::tree(connection, &tree_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn update_menu_tree_pinned_top_count(
        &mut self,
        tree_code: &str,
        pinned_top_count: i64,
    ) -> Result<NavigationMenuTree, NavigationError> {
        let tree_code = tree_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }
                    .update_menu_tree_pinned_top_count(&tree_code, pinned_top_count)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_menus(
        &mut self,
        query: &MenuQuery,
    ) -> Result<NavigationPage<NavigationMenu>, NavigationError> {
        let query = query.to_owned();
        self.connection.call(
            move |connection| SqliteNavigationRepositorySql { connection }.list_menus(&query),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn get_menu(&mut self, menu_code: &str) -> Result<NavigationMenu, NavigationError> {
        let menu_code = menu_code.to_owned();
        self.connection.call(
            move |connection| SqliteNavigationRepositorySql { connection }.get_menu(&menu_code),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn save_menu(&mut self, menu: &NavigationMenu) -> Result<(), NavigationError> {
        let menu = menu.to_owned();
        self.connection.call(
            move |connection| SqliteNavigationRepositorySql { connection }.save_menu(&menu),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_menu(&mut self, menu_code: &str) -> Result<(), NavigationError> {
        let menu_code = menu_code.to_owned();
        self.connection.call(
            move |connection| SqliteNavigationRepositorySql { connection }.delete_menu(&menu_code),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn menu_usage_count(&mut self, menu_code: &str) -> Result<i64, NavigationError> {
        let menu_code = menu_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }.menu_usage_count(&menu_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn menu_has_children(&mut self, menu_code: &str) -> Result<bool, NavigationError> {
        let menu_code = menu_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }.menu_has_children(&menu_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_items(
        &mut self,
        domain_code: &str,
    ) -> Result<Vec<NavigationTreeItem>, NavigationError> {
        let domain_code = domain_code.to_owned();
        self.connection.call(
            move |connection| availability::items(connection, &domain_code),
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn add_item(
        &mut self,
        domain_code: &str,
        item: &NavigationTreeItem,
    ) -> Result<(), NavigationError> {
        let domain_code = domain_code.to_owned();
        let item = item.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }.add_item(&domain_code, &item)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn update_item(
        &mut self,
        domain_code: &str,
        menu_code: &str,
        command: &UpdateMenuItemCommand,
    ) -> Result<(), NavigationError> {
        let domain_code = domain_code.to_owned();
        let menu_code = menu_code.to_owned();
        let command = command.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }.update_item(
                    &domain_code,
                    &menu_code,
                    &command,
                )
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn remove_item(&mut self, domain_code: &str, menu_code: &str) -> Result<(), NavigationError> {
        let domain_code = domain_code.to_owned();
        let menu_code = menu_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }.remove_item(&domain_code, &menu_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn copy_tree(
        &mut self,
        target_domain_code: &str,
        command: &CopyMenuTreeCommand,
    ) -> Result<(), NavigationError> {
        let target_domain_code = target_domain_code.to_owned();
        let command = command.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }
                    .copy_tree(&target_domain_code, &command)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn restore_default_menu_trees(
        &mut self,
        items: &[DefaultNavigationMenuTreeItem],
    ) -> Result<i64, NavigationError> {
        let items = items.to_owned();
        self.connection.call(
            move |connection| {
                SqliteNavigationRepositorySql { connection }.restore_default_menu_trees(&items)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
}
