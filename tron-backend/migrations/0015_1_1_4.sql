-- Changes for 1.1.4 after 1.1.3. All incremental SQL before the next release tag lives in this file.

-- tron:migration:0024_rename_mcp_servers_to_space_mcp
-- Rename built-in MCP Servers menu label to Space MCP for both fresh and upgraded databases.
UPDATE navigation_menu_translations
SET label = '空间MCP'
WHERE menu_id = 734510000000000008 AND locale = 'zh-CN' AND label = 'MCP 服务';

UPDATE navigation_menu_translations
SET label = 'Space MCP'
WHERE menu_id = 734510000000000008 AND locale = 'en-US' AND label = 'MCP Servers';
