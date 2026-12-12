# Wynxer Page Format (.wpf)

Pages are written in `.wpf`, a small DSL that replaces hand-written HTML. A
page declares imports, a title, contents and optional inline scripts:

```wpf
import script app;
import styles styles;

page index {
  page.title = "My page";

  contents {
    element.header1("Welcome"){styles.blue-text};
    element.text("This is written in Wynxer!");
    element.newline();
    element.button("Click me!", app.onClick);
  }

  scripts {
  }
}
```

## Element syntax

Every element is a call:

```wpf
element.<kind>("text", handler){style};
```

- **Kind** — one of the 56 registered kinds.
- **Argument 1** — text content (or `value` / `src` for inputs and images).
- **Argument 2** — an event handler (`app.onClick` or `local.main`) emitted as
  `onclick="onClick()"`.
- **Style binding** — `{styles.blue-text}` or `{local.card}`; the part after
  the final `.` becomes the HTML `class`.

`wynxer elements` lists all 56 kinds. Groups:

| Group | Kinds |
| --- | --- |
| Headings | `header1`–`header6`, `header` |
| Text | `text`, `paragraph`, `span`, `label`, `caption`, `quote`, `code` |
| Interactive | `button`, `link`, `input`, `textarea`, `checkbox`, `radio`, `select`, `option`, `submit` |
| Layout | `div`, `section`, `article`, `header`, `footer`, `nav`, `aside`, `main`, `column`, `row`, `grid`, `stack`, `container`, `card`, `panel` |
| Media | `image`, `video`, `audio`, `icon`, `avatar` |
| Lists/tables | `list`, `orderedList`, `listItem`, `table`, `thead`, `tbody`, `tr`, `th`, `td` |
| Misc | `newline`, `spacer`, `divider`, `hr`, `br` |

## Nesting, bindings, events and components

Layout elements can contain children:

```wpf
element.row {
  element.text("Item");
  text = {count};
  -> onClick;
}
```

- `text = {count};` emits a `data-wynx-bind` attribute for the JS glue.
- `-> onClick;` emits `onclick="onClick()"`.
- `component card("Title");` uses a reusable page fragment.
- Generated CSS gives layout kinds `wynx-row`/`wynx-column`/`wynx-grid`/
  `wynx-stack` classes, with light/dark tokens and a mobile breakpoint.

### Components

Declare a fragment at file level (shared by every page) or inside a page:

```wpf
component card(title, body) {
  element.card {
    element.header3(title);
    element.text(body);
  }
}

page index {
  page.title = "Components";
  contents {
    component card("Hello", "Reusable markup");
  }
}
```

Parameters are positional. The compiler expands the component while lowering
to the IR, so the emitted HTML contains the real elements. Unknown components
and arity mismatches fail `check`, `lint --wpf` and `build`.

### Multiple pages

Every page in the file is built. The first becomes `build/index.html`; the
others become `build/<page>.html` (sanitised). `wynxer serve` resolves clean
URLs such as `/about` to `about.html`.

Validate a single page with `wynxer --wpf page.wpf`. A full showcase lives in
`wynxer/examples/syntax.wpf`.

## Void elements

Write `element.newline();` instead of `<br>` in HTML. The void kinds
(`br`, `hr`, `input`, `img`, plus `newline` and `divider`) need no content
and are emitted self-closing. `spacer` renders as an empty block with the
generated `wynx-spacer` class.

## Special kinds

`checkbox` / `radio` / `submit` get a `type` attribute; `image` / `avatar` get
`alt=""`; `input` uses argument 1 as `value`.

## Build output

`wynxer build <dir>` renders the first `.wpf` page to `build/index.html`,
transpiles `.wynx` files and inline scripts to `build/app.js`, and
concatenates `.css` files into `build/styles.css`.
