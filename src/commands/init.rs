use std::io::{self, Write};
use std::path::Path;

pub fn run(dir: Option<String>) -> io::Result<()> {
    let base = Path::new(dir.as_deref().unwrap_or("."));
    let created = scaffold(base)?;
    if created.is_empty() {
        println!(
            "nuo is already configured in '{}'. Nothing to do.",
            base.display()
        );
    } else {
        println!("Initialized nuo configuration in '{}'.", base.display());
        for path in created {
            println!("- {path}");
        }
    }
    Ok(())
}

fn scaffold(base: &Path) -> io::Result<Vec<&'static str>> {
    let mut created = Vec::new();
    for dir in [
        ".nuo",
        ".agents",
        ".agents/skills",
        ".nuo/instructions",
        ".agents/skills/example",
    ] {
        let path = base.join(dir);
        if path.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Refusing to scaffold through symlink {}", path.display()),
            ));
        }
        std::fs::create_dir_all(path)?;
    }
    let guide = agents_md_template(base);
    for (relative, contents) in [
        (".nuo/instructions/.keep", ""),
        (".agents/skills/example/SKILL.md", example_skill_template()),
        ("AGENTS.md", guide.as_str()),
        (".gitignore", nuo_gitignore()),
    ] {
        match std::fs::File::create_new(base.join(relative)) {
            Ok(mut file) => {
                file.write_all(contents.as_bytes())?;
                created.push(relative);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(created)
}

fn example_skill_template() -> &'static str {
    "---\n\
     name: example\n\
     description: An example skill showing the frontmatter format.\n\
     short-description: Example skill\n\
     ---\n\
     \n\
     # Example Skill\n\
     \n\
     Edit this file or add more `.agents/skills/<name>/SKILL.md` files to teach\n\
     nuo domain-specific conventions, build steps, or review checklists.\n"
}

fn agents_md_template(base: &Path) -> String {
    let project_name = base
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("this project");
    format!(
        "# {name} — Agent Guide\n\n\
         Background, architecture, and conventions coding agents need to work\n\
         effectively in this repository. Fill in the sections below as the\n\
         project matures.\n\n\
         ## Overview\n\n\
         Describe what `{name}` does and its high-level architecture.\n\n\
         ## Build & Test\n\n\
         ```\n\
         # build\n\
         # test\n\
         # lint\n\
         ```\n\n\
         ## Conventions\n\n\
         - Coding style and patterns\n\
         - Where new code should go\n\
         - Anything an agent must know before editing\n",
        name = project_name
    )
}

fn nuo_gitignore() -> &'static str {
    "# nuo\n.nuo/session.json\n.nuo/sessions/\n"
}
