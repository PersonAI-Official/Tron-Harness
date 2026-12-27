/**
 * 导航示例能力包 — 最小 `sidebar.widget` surface。
 *
 * 外部能力包的 Widget 菜单必须指向本包 `tron/surfaces.json` 声明的
 * `sidebar.widget` surface（`pack:<packId>/<surfaceId>`）；它不能使用
 * `Internal` 去指宿主内置页面。本文件只演示这一条链路，没有网络请求。
 */
export function apply(ctx) {
  const runtime = window.__TRON_UI_RUNTIME__;
  if (!runtime || !runtime.React) {
    throw new Error("[navigation-example] window.__TRON_UI_RUNTIME__ is unavailable");
  }
  const h = runtime.React.createElement;

  function NavExampleWidget(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const zh = String(locale).toLowerCase().startsWith("zh");
    return h(
      "div",
      {
        className: "nav-example-widget",
        "data-nav-example-slot": "nav-widget",
        style: { display: "flex", flexDirection: "column", gap: "2px", minWidth: 0, fontSize: "12.5px" },
      },
      h("strong", null, zh ? "导航示例" : "Navigation example"),
      h(
        "span",
        { style: { opacity: 0.75 } },
        zh
          ? "这个侧栏微件由本包 tron/surfaces.json 的 sidebar.widget surface 声明。"
          : "This sidebar widget is declared by this pack's tron/surfaces.json sidebar.widget surface.",
      ),
    );
  }

  ctx.slots.register("nav-widget", NavExampleWidget);
}

export default apply;
