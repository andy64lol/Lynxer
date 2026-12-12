# Wynxer Page Format (`.wpf`)

`.wpf` is a very simplified DSL that describes a page's structure. Wynxer
turns it into HTML and CSS, so the author never has to write HTML
directly.

## File layout

A `.wpf` file starts with imports, then one or more `page` blocks.

```wpf
import script app;
import styles styles;

page index {
    page.title = "Main";
    contents {
        element.header1("Hello World!"){styles.blue-text};
        ignore(".blue-text behind the elements from the css");
        element.button("Click me!", app.onClick);
        element.newline();
        element.text("This is written in Wynxer!"){styles.blue-text};
        element.button("Greet me!", local.main);
    };
    scripts {
        fn main() {
            alert("Hello!");
        }
        export main;
    }
}
```

## Imports

| Form | Meaning |
| --- | --- |
| `import script <name>;` | import a Wynxer script module |
| `import styles <name>;` | import a CSS stylesheet |

## Page

- `page <name> { ... }` — declares a page. The entry page is `index`.
- `page.title = "...";` — sets the page title.
- `contents { ... }` — the body of the page: elements, `ignore(...)`, assignments.
- `scripts { ... }` — local Wynxer scripts; `fn` declares a function, `export name;` exports it so elements can bind to it (`local.main`).

## Elements

An element is written `element.<kind>("text", handler){style};`. The text and
handler are optional depending on the kind; the style binding is optional and
references an imported stylesheet (`styles.blue-text`) or a local class.

Media elements take their source as the first argument and alt text as the
second: `element.image("photo.png", "A photo");`. Inputs take their value:
`element.input("default");`. Links take their label and href:
`element.link("Docs", "https://example.com");`.

See [elements.md](elements.md) for the complete list of kinds.

## Components

A component is a reusable fragment declared at file level (shared by every
page) or inside a page. Parameters are positional and substituted into the
body when the component is used.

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

The compiler expands components while lowering to the IR, so the generated
HTML contains the real elements, not a placeholder or a client-side runtime.
Unknown component names and the wrong number of arguments are reported by
`wynxer check`, `wynxer lint --wpf` and `wynxer build`.

## Multiple pages

Every `page` is emitted. The first page becomes `build/index.html`; the others
become `build/<page>.html` (the name is sanitised to a safe filename). All
pages share `app.js` and `styles.css`, and `wynxer serve` resolves clean URLs
such as `/about` to `about.html`.

## Styling

Styles are plain CSS files imported with `import styles <name>;` and referenced
as `<name>.<class>` in the `{...}` binding of an element.

## See also

- [elements.md](elements.md) — the element API
- [language.md](language.md) — the Wynxer language
- [CLI.md](CLI.md) — the command line
