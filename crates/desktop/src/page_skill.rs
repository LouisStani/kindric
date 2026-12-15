//! The skill that tells agents how to rework an interface with the user (decisions 820, 821): a
//! static page drawn from the project's real screen, shown with the `edit_page` tool until the
//! user approves it, then brought into the real code. Written at each start beside `kindric-ui`
//! (`ui_skill`).

pub const NAME: &str = "kindric-page";

pub const TEXT: &str = r#"---
name: kindric-page
description: Rework a screen of any project with the user, who changes it by hand in kindric - you write a static version of the real screen, the edit_page tool shows it, the user changes colors, texts, sizes and order or comments, you apply it until they approve, then you change the real code. Use when the user wants to design, redo, adjust or simplify an interface, a page, a window or a component, or asks for an interactive version of a screen they can modify.
---

# Reworking a screen with the user

The user sees your page in kindric's window, selects elements, changes them and comments them. You get a list of changes, never a guess to make from a screenshot. The tool is `edit_page` of kindric's MCP server. If you do not have it, say so and stop: kindric must be installed, and it is not offered to accounts of a closed group.

## 1. Read the real screen

Read the code of the screen: its structure, its texts, and where its colors, sizes, spacing and fonts come from (CSS variables, theme file, QML or Rust constants). Run or capture the real screen when you can. If the user did not say which screen, ask. If the screen does not exist yet, start from the nearest one of the project.

## 2. Write the page

One HTML file in a new folder of its own, outside the project (a temporary folder): the page can read every file beside it, and the project keeps nothing to clean up.

- The real look: the same colors, fonts, sizes and texts as the code, with made-up data that looks real. Never a generic style.
- Colors, spacing and sizes the project shares go in variables of `:root`, in a `<style>` of the page, with the project's own names: the window offers them to the user.
- Everything is written in the HTML, closed menus and hidden tabs included. A short script may show and hide them (a class, `hidden`). Never build or redraw elements with a script: the user's changes would be lost, and you could not find them in the file.
- Give an `id` to the parts that matter: the changes name them.
- A framework's screen (React, Qt, a terminal) is redrawn in plain HTML and CSS.
- No network: no CDN, no remote font or image. Put what is needed in the file or beside it.
- Draw the window at its real size when it is not a web page.

## 3. Show it, apply, show it again

Call `edit_page` with the file's path and a `note` of one sentence. The call lasts as long as the user needs: do nothing else meanwhile.

It gives back numbered changes such as:

```
1. #save « Save »: background-color #333333 → var(--accent)
2. #tabs > a:nth-child(3) « Accounts »: moved before #tabs > a:nth-child(1) « General »
3. #theme: comment « make it a list »
```

- The selectors are those of your file before the changes. Find every element first, then apply the changes in order.
- Make each change in the style the page already has: the class or the variable, not a `style` attribute.
- A color or a size changed on one element of a kind: when it clearly holds for all of them, change the shared rule and say it in the next `note`. Otherwise change that element alone.
- A comment is a request: do it, and nothing more.
- Change nothing the user did not ask for.

Then call `edit_page` again with the same path. Go on until the user approves. If they close the window, ask what they want instead of showing it again.

## 4. Bring it into the real code

Once approved, the page is the reference.

1. List what differs between the approved page and the real screen, and change the real code for each, in the project's own way: its components, its variables, its naming. Never paste the page into the project.
2. Run the project's checks, then look at the real screen (run it or capture it) and compare it with the page.
3. Tell the user what changed, and what could not be made the same and why.
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_can_read_its_header() {
        let header = TEXT.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---\n")).unwrap().0;
        let lines: Vec<&str> = header.lines().collect();
        assert_eq!(lines[0], format!("name: {NAME}"));
        let description = lines[1].strip_prefix("description: ").unwrap();
        // A « : » would end the value for a YAML reader; Claude Code keeps 1024 characters.
        assert!(!description.contains(": ") && description.len() < 1024, "{description}");
        assert_eq!(lines.len(), 2);
        assert!(TEXT.contains("`edit_page`"));
    }
}
