-- Changes for 1.1.3 after 1.1.2. All incremental SQL before the next release tag lives in this file.

-- tron:migration:0022_strip_windows_verbatim_paths
-- Strip redundant Windows verbatim prefixes (\\?\ and \\?\UNC\) from historical persisted paths.
CREATE TEMP TABLE _verbatim_directory_map (
    old_code TEXT PRIMARY KEY,
    keep_code TEXT NOT NULL,
    normalized_path TEXT NOT NULL,
    old_archived INTEGER NOT NULL
);

INSERT INTO _verbatim_directory_map (old_code, keep_code, normalized_path, old_archived)
SELECT
    d.directory_code,
    COALESCE(
        (
            SELECT k.directory_code
            FROM directories k
            WHERE k.workspace_code = d.workspace_code
              AND k.execution_host = d.execution_host
              AND k.canonical_path = CASE
                  WHEN substr(d.canonical_path, 1, 8) = '\\?\UNC\' AND length(d.canonical_path) > 8
                      THEN '\\' || substr(d.canonical_path, 9)
                  ELSE substr(d.canonical_path, 5)
              END
            ORDER BY k.archived ASC, k.directory_code ASC
            LIMIT 1
        ),
        d.directory_code
    ) AS keep_code,
    CASE
        WHEN substr(d.canonical_path, 1, 8) = '\\?\UNC\' AND length(d.canonical_path) > 8
            THEN '\\' || substr(d.canonical_path, 9)
        ELSE substr(d.canonical_path, 5)
    END AS normalized_path,
    d.archived
FROM directories d
WHERE (substr(d.canonical_path, 1, 8) = '\\?\UNC\' AND length(d.canonical_path) > 8)
   OR (
       substr(d.canonical_path, 1, 4) = '\\?\'
       AND length(d.canonical_path) <= 263
       AND substr(d.canonical_path, 6, 2) = ':\'
       AND (
           unicode(substr(d.canonical_path, 5, 1)) BETWEEN 65 AND 90
           OR unicode(substr(d.canonical_path, 5, 1)) BETWEEN 97 AND 122
       )
   );

UPDATE directories
SET archived = 0
WHERE directory_code IN (
    SELECT keep_code FROM _verbatim_directory_map
    WHERE old_code <> keep_code AND old_archived = 0
);

UPDATE workspace_session_links
SET business_json = json_set(
    business_json,
    '$.directory_code',
    (
        SELECT m.keep_code FROM _verbatim_directory_map m
        WHERE m.old_code <> m.keep_code
          AND m.old_code = json_extract(workspace_session_links.business_json, '$.directory_code')
    )
)
WHERE json_extract(business_json, '$.directory_code') IN (
    SELECT old_code FROM _verbatim_directory_map WHERE old_code <> keep_code
);

UPDATE workspace_session_links
SET business_json = json_set(
    business_json,
    '$.working_directory_code',
    (
        SELECT m.keep_code FROM _verbatim_directory_map m
        WHERE m.old_code <> m.keep_code
          AND m.old_code = json_extract(workspace_session_links.business_json, '$.working_directory_code')
    )
)
WHERE json_extract(business_json, '$.working_directory_code') IN (
    SELECT old_code FROM _verbatim_directory_map WHERE old_code <> keep_code
);

DELETE FROM topic_references
WHERE kind = 'Directory'
  AND EXISTS (
      SELECT 1
      FROM _verbatim_directory_map m
      JOIN topic_references existing
        ON existing.project_code = topic_references.project_code
       AND existing.kind = 'Directory'
       AND existing.target_code = m.keep_code
       AND existing.connection_code = topic_references.connection_code
      WHERE m.old_code <> m.keep_code
        AND m.old_code = topic_references.target_code
  );

UPDATE topic_references
SET target_code = (
    SELECT m.keep_code FROM _verbatim_directory_map m
    WHERE m.old_code <> m.keep_code
      AND m.old_code = topic_references.target_code
)
WHERE kind = 'Directory'
  AND target_code IN (
      SELECT old_code FROM _verbatim_directory_map WHERE old_code <> keep_code
  );

UPDATE resource_files
SET producer_directory_code = (
    SELECT m.keep_code FROM _verbatim_directory_map m
    WHERE m.old_code <> m.keep_code
      AND m.old_code = resource_files.producer_directory_code
)
WHERE producer_directory_code IN (
    SELECT old_code FROM _verbatim_directory_map WHERE old_code <> keep_code
);

DELETE FROM directories
WHERE directory_code IN (
    SELECT old_code FROM _verbatim_directory_map WHERE old_code <> keep_code
);

UPDATE directories
SET canonical_path = (
    SELECT m.normalized_path FROM _verbatim_directory_map m
    WHERE m.old_code = m.keep_code
      AND m.old_code = directories.directory_code
)
WHERE directory_code IN (
    SELECT old_code FROM _verbatim_directory_map WHERE old_code = keep_code
);

DROP TABLE _verbatim_directory_map;

UPDATE external_session_imports
SET original_cwd = CASE
    WHEN substr(original_cwd, 1, 8) = '\\?\UNC\' AND length(original_cwd) > 8
        THEN '\\' || substr(original_cwd, 9)
    ELSE substr(original_cwd, 5)
END
WHERE original_cwd IS NOT NULL
  AND (
      (substr(original_cwd, 1, 8) = '\\?\UNC\' AND length(original_cwd) > 8)
      OR (
          substr(original_cwd, 1, 4) = '\\?\'
          AND length(original_cwd) <= 263
          AND substr(original_cwd, 6, 2) = ':\'
          AND (
              unicode(substr(original_cwd, 5, 1)) BETWEEN 65 AND 90
              OR unicode(substr(original_cwd, 5, 1)) BETWEEN 97 AND 122
          )
      )
  );

UPDATE platform_mcp_servers
SET working_directory = CASE
    WHEN substr(working_directory, 1, 8) = '\\?\UNC\' AND length(working_directory) > 8
        THEN '\\' || substr(working_directory, 9)
    ELSE substr(working_directory, 5)
END
WHERE working_directory IS NOT NULL
  AND (
      (substr(working_directory, 1, 8) = '\\?\UNC\' AND length(working_directory) > 8)
      OR (
          substr(working_directory, 1, 4) = '\\?\'
          AND length(working_directory) <= 263
          AND substr(working_directory, 6, 2) = ':\'
          AND (
              unicode(substr(working_directory, 5, 1)) BETWEEN 65 AND 90
              OR unicode(substr(working_directory, 5, 1)) BETWEEN 97 AND 122
          )
      )
  );

UPDATE registry_skills
SET registry_path = CASE
    WHEN substr(registry_path, 1, 8) = '\\?\UNC\' AND length(registry_path) > 8
        THEN '\\' || substr(registry_path, 9)
    ELSE substr(registry_path, 5)
END
WHERE (substr(registry_path, 1, 8) = '\\?\UNC\' AND length(registry_path) > 8)
   OR (
       substr(registry_path, 1, 4) = '\\?\'
       AND length(registry_path) <= 263
       AND substr(registry_path, 6, 2) = ':\'
       AND (
           unicode(substr(registry_path, 5, 1)) BETWEEN 65 AND 90
           OR unicode(substr(registry_path, 5, 1)) BETWEEN 97 AND 122
       )
   );

-- tron:migration:0023_sidebar_sort_order
-- Persist sidebar display order for projects (work topics), directories (workspaces), and chat sessions.

ALTER TABLE projects ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0;

WITH ranked AS (
    SELECT project_code,
           (ROW_NUMBER() OVER (PARTITION BY workspace_code ORDER BY updated_at DESC, id DESC) - 1) * 65536 AS pos
    FROM projects
)
UPDATE projects
SET sort_order = (SELECT pos FROM ranked WHERE ranked.project_code = projects.project_code);

CREATE INDEX IF NOT EXISTS idx_projects_workspace_sort
    ON projects(workspace_code, status, sort_order);

ALTER TABLE directories ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0;

WITH ranked AS (
    SELECT directory_code,
           (ROW_NUMBER() OVER (PARTITION BY workspace_code ORDER BY lower(display_name) ASC, directory_code ASC) - 1) * 65536 AS pos
    FROM directories
)
UPDATE directories
SET sort_order = (SELECT pos FROM ranked WHERE ranked.directory_code = directories.directory_code);

CREATE INDEX IF NOT EXISTS idx_directories_workspace_sort
    ON directories(workspace_code, archived, sort_order);

ALTER TABLE workspace_session_links ADD COLUMN sort_order INTEGER;

CREATE INDEX IF NOT EXISTS idx_workspace_session_links_workspace_sort
    ON workspace_session_links(workspace_code, sort_order);
