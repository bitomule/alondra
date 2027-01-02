// implements: task-specs-screen
//! What Probata says, in the user's language. Probata writes only English and takes no language, so
//! each of its sentences has its Spanish here. A sentence keeps as they are the names, titles and
//! steps the author of the specs wrote and the words of the language, such as `then`.
use alondra_language::Lang;

/// The Probata whose sentences this file holds. Another version may say something else: read its
/// sentences again before changing it.
pub const SENTENCES_OF: &str = "0.14.0";

/// A problem Probata reports. One without a Spanish text says its code, never the English sentence.
pub fn problem(code: &str, message: &str, lang: Lang) -> String {
    match lang {
        Lang::En => message.to_owned(),
        Lang::Es => known_problem(message).unwrap_or_else(|| format!("Probata señala un error en esta línea ({code})")),
    }
}

/// The problems the sheet and the preview say in plain words, whichever the language.
pub fn plain(code: &str, message: &str, lang: Lang) -> Option<String> {
    let named = || message.split('`').nth(1).unwrap_or_default().trim_start_matches('<').trim_end_matches('>');
    let said = |en: &str, es: &str| if lang == Lang::Es { es.to_owned() } else { en.to_owned() };
    Some(match code {
        "P113" if message.contains("`then`") => said("What happens at the end is missing", "Falta decir qué pasa al final"),
        "P113" if message.contains("`when`") => said("What is done is missing", "Falta decir qué se hace"),
        "P095" if message.contains("decision") && !message.contains("supersede") => said("There is no decision with that name", "No hay ninguna decisión con ese nombre"),
        "P123" if message.contains("judged") || message.contains("non-empty") => said("What whoever reviews it looks at is missing", "Falta decir en qué se fija quien lo revisa"),
        "P124" if message.contains("judged") || message.contains("non-empty") => said("Which capture to look at is missing", "Falta decir qué captura hay que mirar"),
        "P122" => if lang == Lang::Es { format!("No hay ninguna columna «{}» en los casos", named()) } else { format!("The cases have no column “{}”", named()) },
        "P096" if named().starts_with("rests on ") => said("There is no decision with that name", "No hay ninguna decisión con ese nombre"),
        "P070" => said("Another one here already has that name", "Aquí ya hay otro con ese nombre"),
        "P065" => said("The state it starts in is missing", "Falta decir en qué estado empieza"),
        "P066" => if lang == Lang::Es { format!("No hay ningún estado «{}»", named()) } else { format!("There is no state “{}”", named()) },
        "W104" => said("Nothing leads to this state", "Nada lleva a este estado"),
        "W105" => said("Nothing leaves this state", "De este estado no se sale"),
        _ => return None,
    })
}

/// The Spanish of a problem, or none for a sentence this file does not hold.
pub fn known_problem(message: &str) -> Option<String> {
    PROBLEMS.iter().find_map(|(english, spanish)| Some(fill(spanish, &holes(english, message)?)))
}

/// What a completion is, or none when it has no text in `lang`.
pub fn completion(detail: &str, lang: Lang) -> Option<String> {
    if lang == Lang::En {
        return Some(detail.to_owned());
    }
    if let Some(title) = detail.strip_prefix("decision: ") {
        return Some(format!("decisión: {title}"));
    }
    if let Some((kind, boundary)) = detail.split_once(" of boundary ") {
        return Some(format!("{} de la frontera {boundary}", crossing(kind)?));
    }
    Some(match detail {
        "keyword" => "palabra clave",
        "runs the tests" => "ejecuta las pruebas",
        "judgment" => "juicio",
        "reminder for a person" => "recordatorio para una persona",
        "component" => "componente",
        "rule" => "regla",
        "term" => "término",
        "machine" => "máquina de estados",
        "transition" => "transición",
        _ => return None,
    }.to_owned())
}

fn crossing(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "operations" => "operaciones",
        "events" => "eventos",
        "data" => "datos",
        _ => return None,
    })
}

/// The explanation of a name, in Markdown. Only its first line, and what Probata says of a tag that
/// proves a rule, are Probata's: the rest is the text of the specs. None when it has no text in `lang`.
pub fn explanation(markdown: &str, lang: Lang) -> Option<String> {
    if lang == Lang::En {
        return Some(markdown.to_owned());
    }
    let (head, body) = markdown.split_once("\n\n").map_or((markdown, None), |(head, body)| (head, Some(body)));
    let (kind, named) = head.strip_prefix("**")?.split_once("** ")?;
    let (kind, named, body) = match kind {
        "ADR" => {
            let (id, status) = named.strip_suffix(')')?.rsplit_once(" (")?;
            ("Decisión", format!("{id} ({})", decision_status(status)?), body.map(str::to_owned))
        }
        "state" => ("Estado", named.replacen("` of machine `", "` de la máquina de estados `", 1), body.map(str::to_owned)),
        "runs the tests" => ("Ejecuta las pruebas", named.to_owned(), body.and_then(proof)),
        "judgment" => ("Juicio", named.to_owned(), body.and_then(proof)),
        "reminder for a person" => ("Recordatorio para una persona", named.to_owned(), body.and_then(proof)),
        "rule" => ("Regla", named.to_owned(), body.map(rule)),
        "term" => ("Término", named.to_owned(), body.map(str::to_owned)),
        "machine" => ("Máquina de estados", named.to_owned(), body.map(str::to_owned)),
        "transition" => ("Transición", named.to_owned(), body.map(str::to_owned)),
        _ => return None,
    };
    Some(match body {
        Some(body) => format!("**{kind}** {named}\n\n{body}"),
        None => format!("**{kind}** {named}"),
    })
}

fn decision_status(status: &str) -> Option<&'static str> {
    Some(match status {
        "accepted" => "aceptada",
        "superseded" => "sustituida",
        "rejected" => "rechazada",
        _ => return None,
    })
}

/// The last line of a rule says what proves it, as Probata adds it.
fn rule(body: &str) -> String {
    match body.rsplit_once("\n\n**verify** ") {
        Some((text, ways)) if !ways.contains('\n') => format!("{text}\n\n**se comprueba con** {ways}"),
        _ => body.to_owned(),
    }
}

fn proof(detail: &str) -> Option<String> {
    if let Some(found) = holes("Judgment: %1 judged by %2. Record it with %3.", detail) {
        let kind = match found[0] {
            "capture" => "de una captura",
            "video" => "de un vídeo",
            _ => "",
        };
        let by = match found[1] {
            "agent" => "un agente",
            "person" => "una persona",
            _ => return None,
        };
        let space = if kind.is_empty() { "" } else { " " };
        return Some(format!("Juicio{space}{kind}, a cargo de {by}. Se registra con {}.", found[2]));
    }
    if let Some(path) = detail.strip_prefix("Runner: ") {
        return Some(format!("Programa que lo ejecuta: {path}"));
    }
    Some(match detail {
        "Manual reminder. No recorded verdict." => "Recordatorio manual, sin resultado registrado.",
        "Not installed." => "Sin instalar.",
        _ => return None,
    }.to_owned())
}

/// What `text` holds at each `%1`, `%2`… of `pattern`, or none when it is another sentence.
fn holes<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut parts = pattern.split('%');
    let mut rest = text.strip_prefix(parts.next()?)?;
    let mut found = vec![];
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        let literal = &part[1..];
        let at = match parts.peek() {
            None => rest.strip_suffix(literal)?.len(),
            Some(_) => rest.find(literal)?,
        };
        found.push(&rest[..at]);
        rest = &rest[at + literal.len()..];
    }
    (rest.is_empty()).then_some(found)
}

fn fill(pattern: &str, found: &[&str]) -> String {
    let mut parts = pattern.split('%');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let index = part.as_bytes()[0] - b'1';
        out.push_str(found[index as usize]);
        out.push_str(&part[1..]);
    }
    out
}

/// Each sentence with `%1`, `%2`… where Probata writes a name, in order, and its Spanish. The first
/// that fits is taken, so a narrower one goes before a wider one. A tail another program wrote (the
/// TOML reader, the system) has no Spanish, and its number is left out.
const PROBLEMS: &[(&str, &str)] = &[
    // Reading a file.
    ("cannot read: %1", "el fichero no se puede leer"),
    ("not valid TOML: %1", "el fichero no se puede leer desde aquí: el TOML no es válido"),
    ("not a Gherkin file: Gherkin stopped at a fatal error, usually a `# language:` line that names a language it does not know",
        "el fichero no se puede leer desde aquí: la lectura se detuvo, casi siempre por una línea `# language:` con un idioma que Gherkin no conoce"),
    ("not a Gherkin file: this is not where Gherkin expects a keyword, a step, a tag, a table or a description",
        "el fichero no se puede leer desde aquí: en esta línea no puede ir una palabra clave, un paso, una etiqueta, una tabla ni una descripción"),
    ("proposed file `%1` is not a spec under the paths read: it is not read", "el fichero propuesto `%1` no se lee: no es una spec de las carpetas que se leen"),
    // Features.
    ("`@spec:` is `@spec:<component>.<name>`: the component, a dot and the id of the rule this feature is",
        "`@spec:` se escribe `@spec:<component>.<name>`: el componente, un punto y el identificador de la regla que es este fichero"),
    ("a feature needs a title with letters or digits: its component id is the title's slug",
        "`Feature:` necesita un título con letras o números: de él sale el identificador del componente"),
    ("`%1`, the component of the feature, is not a valid component name: use kebab-case starting with a letter",
        "`%1` no vale como nombre de componente: usa minúsculas y guiones, empezando por una letra"),
    ("a feature's background has no rule to belong to: put it in a `Rule`, whose background is the `given` of the parent rule",
        "el `Background` de este fichero no pertenece a ninguna regla: ponlo dentro de un `Rule`, donde es el `given` de la regla superior"),
    ("`@id:%1`: an id is lowercase letters, digits, dots and hyphens",
        "`@id:%1`: un identificador lleva solo minúsculas, números, puntos y guiones"),
    ("`%1:` needs a value on the same line", "`%1:` necesita un valor en la misma línea"),
    ("steps go `Given`, then `When`, then `Then`: a rule is a context, an action and its outcome",
        "los pasos van en orden, `Given`, `When` y `Then`: una regla es un contexto, una acción y su resultado"),
    ("a doc string is not read: a step is a text and, for `Given`, a data table",
        "los bloques de texto entre comillas no se leen: un paso es un texto y, en `Given`, una tabla de datos"),
    ("only a `Given` step carries a data table", "solo un paso `Given` lleva una tabla de datos"),
    ("a table cell cannot hold `|` or a line break", "una celda de una tabla no puede llevar `|` ni un salto de línea"),
    ("rule \"%1\" needs a title with letters or digits: its id is the title's slug",
        "la regla «%1» necesita un título con letras o números: de él sale su identificador"),
    ("a background holds `Given` steps only: they are the `given` of the parent rule",
        "un `Background` lleva solo pasos `Given`: son el `given` de la regla superior"),
    ("a rule has one `Examples` table", "una regla tiene una sola tabla `Examples`"),
    ("`Examples` needs a table: a header row and at least one more", "`Examples` necesita una tabla: la fila de cabecera y al menos otra"),
    // The TOML file of a component and of the project.
    ("a component's TOML file sits beside the `.feature` file of the same name",
        "el fichero TOML de un componente va junto al `.feature` del mismo nombre"),
    ("`%1`: probata.toml holds `global`, `[runner.<name>]` and `[judge.<kind>]` tables",
        "`%1`: probata.toml contiene `global` y las tablas `[runner.<name>]` y `[judge.<kind>]`"),
    ("`[method.…]` is the form before 0.11: a rule needs no method, and a judgment is the tag `@agent`, `@person`, `@capture` or `@video`; run `probata migrate`",
        "`[method.…]` es la forma anterior a la 0.11: una regla no necesita método, y un juicio es la etiqueta `@agent`, `@person`, `@capture` o `@video`; ejecuta `probata migrate`"),
    ("`global` is a list of paths or globs relative to the root",
        "`global` es una lista de rutas o patrones a partir de la raíz"),
    ("`judge.%1`: the kinds are `agent`, `person`, `capture` and `video`, each with an optional `instructions = \"<file>\"`; a capture or a video may say `by = \"person\"`",
        "`judge.%1`: los tipos son `agent`, `person`, `capture` y `video`, cada uno con un `instructions = \"<file>\"` opcional; una captura o un vídeo admiten `by = \"person\"`"),
    ("`%1`: a component's file holds `depends`, `exempt`, `[term.<id>]`, `[boundary.<id>]` and `[machine.<Name>]`",
        "`%1`: el fichero de un componente contiene `depends`, `exempt`, `[term.<id>]`, `[boundary.<id>]` y `[machine.<Name>]`"),
    ("`method.%1` holds `uses = \"package/capability\"`, or `judged = \"agent\" | \"person\" | \"capture\" | \"video\"` with an optional `by`, and for a judgment an optional `instructions = \"<file>\"`",
        "`method.%1` lleva `uses = \"package/capability\"`, o `judged = \"agent\" | \"person\" | \"capture\" | \"video\"` con un `by` opcional; un juicio admite además `instructions = \"<file>\"`"),
    ("`runner.%1` needs `path = \"<its executable, relative to the root>\"`",
        "`runner.%1` necesita `path = \"<its executable, relative to the root>\"`: la ruta de su ejecutable desde la raíz"),
    ("`runner.%1` is a text, a number, true or false, or a list of them", "`runner.%1` es un texto, un número, `true` o `false`, o una lista de ellos"),
    ("`boundary.%1` is a text or a list; an outside consumer is `{ outside = \"…\" }`",
        "`boundary.%1` es un texto o una lista; un consumidor externo se escribe `{ outside = \"…\" }`"),
    ("`term.%1` holds `says = \"…\"` and nothing else", "`term.%1` lleva `says = \"…\"` y nada más"),
    ("`%1` is a list of texts", "`%1` es una lista de textos"),
    ("`%1` is a table", "`%1` es una tabla"),
    ("`%1` holds `[%2.<name>]` tables", "`%1` contiene tablas `[%2.<name>]`"),
    ("`%1`: paths are relative to the repository root, without `.` or `..`", "`%1`: las rutas parten de la raíz del repositorio, sin `.` ni `..`"),
    ("`%1` is not a valid term name: use kebab-case like `reserve-the-average`",
        "`%1` no vale como nombre de término: usa minúsculas y guiones, como `reserve-the-average`"),
    ("term `%1` needs `says`", "al término `%1` le falta `says`"),
    // Methods and runners.
    ("method `%1`: declare a verification method with a kebab-case name and optionally `uses = \"<package>/<capability>\"`, or `judged = \"capture\" | \"video\"` with `by = \"agent\" | \"person\"`, or `judged = \"agent\" | \"person\"`, any of them with an optional `instructions = \"<file>\"` (`manual` takes none)", "el método `%1` está mal declarado: usa un nombre en minúsculas y guiones, y si lo necesita `uses = \"<package>/<capability>\"`, o `judged = \"capture\" | \"video\"` con `by = \"agent\" | \"person\"`, o `judged = \"agent\" | \"person\"`; todos admiten `instructions = \"<file>\"` (`manual` no lleva ninguno)"),
    ("method `%1` already declared at %2", "el método `%1` ya está declarado en %2"),
    ("`%1` is not a valid runner name: use kebab-case, and none of %2, %3 or %4",
        "`%1` no sirve como nombre de `runner`: usa minúsculas y guiones, y ninguno de estos: %2, %3 ni %4"),
    ("`%1`: a runner's path is relative to the root, without `.` or `..`", "`%1`: la ruta de un `runner` parte de la raíz, sin `.` ni `..`"),
    ("duplicate runner for `%1`", "`%1` tiene más de un `runner`"),
    ("runner `%1` needs a declared automated method", "el `runner` `%1` necesita un método automático declarado"),
    ("unknown verification method `%1`: declare `[method.%2]` in probata.toml",
        "no existe el método de verificación `%1`: declara `[method.%2]` en probata.toml"),
    ("repeated verification method `%1`", "el método de verificación `%1` está repetido"),
    ("verify expects unquoted method names", "`verify` lleva nombres de métodos sin comillas"),
    ("verify needs a non-empty list of method names", "`verify` necesita una lista con al menos un método"),
    ("inputs must be a list of project paths", "`inputs` es una lista de rutas del proyecto"),
    ("inputs must be relative to the project root", "las rutas de `inputs` parten de la raíz del proyecto"),
    ("selectors must be a list of project paths", "`selectors` es una lista de rutas del proyecto"),
    ("%1 must be a positive duration such as 10min", "`%1` es una duración mayor que cero, como 10min"),
    ("expected package/capability", "`uses` se escribe `package/capability`"),
    ("invalid name, protocol or version in %1", "el nombre, el protocolo o la versión de %1 no son válidos"),
    ("unknown capability %1", "el paquete no ofrece %1"),
    ("invalid command %1", "el programa %1 no es válido"),
    ("missing command %1", "falta el programa %1"),
    ("%1: unknown limit `%2`: only `execution`", "%1: no existe el límite `%2`; solo `execution`"),
    ("extensions/%1/extension.json: %2", "el fichero extensions/%1/extension.json no se puede leer"),
    ("method %1 uses %2: its runner must be \"%3\", or give none", "el método %1 usa %2: su `runner` tiene que ser «%3», o ninguno"),
    ("method %1 uses %2, which is not installed: install it or drop the runner", "el método %1 usa %2, que no está instalado: instálalo o quita el `runner`"),
    ("%1 (os error %2)", "un fichero del paquete no se puede leer (error %2 del sistema)"),
    // Rules.
    ("rule `%1` needs a method: tag its scenario with a declared method, such as `@unit`",
        "a la regla `%1` le falta un método: pon en su escenario la etiqueta de uno declarado, como `@unit`"),
    ("rule `%1` needs a `%2`", "a la regla `%1` le falta un `%2`"),
    ("`%1` needs non-empty text, or a list of them: one per step", "`%1` necesita un texto, o una lista con uno por paso"),
    ("unknown property `%1`: expected given, when, then, examples, verify, criteria, evidence, assets, crosses, rests on or applies to",
        "no existe la propiedad `%1`: se admiten given, when, then, examples, verify, criteria, evidence, assets, crosses, rests on y applies to"),
    ("each step of `given` is a text or a table", "cada paso de `given` es un texto o una tabla"),
    ("a table in `given` follows the step it belongs to", "una tabla de `given` va detrás del paso al que pertenece"),
    ("every row of a table has the same number of cells", "todas las filas de una tabla tienen el mismo número de celdas"),
    ("a step of `given` needs text", "un paso de `given` necesita texto"),
    ("`Given` steps are a list of texts, each with an optional data table", "los pasos `Given` son una lista de textos, cada uno con una tabla de datos opcional"),
    ("`Examples:` is a table: a header row and at least one more, each `| a | b |`",
        "`Examples:` es una tabla: la fila de cabecera y al menos otra, cada una `| a | b |`"),
    ("`Examples:` is a table of rows `| a | b |`", "`Examples:` es una tabla con filas `| a | b |`"),
    ("`<%1>` names no column of the rule's `examples`", "`<%1>` no es ninguna columna de los `examples` de la regla"),
    ("rule `%1` is judged: give `criteria`, what the judge checks", "la regla `%1` se comprueba con un juicio: escribe en `criteria` qué se mira"),
    ("criteria needs a non-empty list of texts: what the judge checks", "`criteria` necesita al menos un texto: lo que mira quien juzga"),
    ("criteria is for rules a judgment proves",
        "`criteria` es solo para reglas que se comprueban con un juicio"),
    ("rule `%1` is judged on a capture or a video: give `evidence`, the files to look at",
        "la regla `%1` se juzga con una captura o un vídeo: escribe en `evidence` los ficheros que hay que mirar"),
    ("evidence `%1` must be a path relative to the root, without `..`", "`%1`, en `evidence`, tiene que ser una ruta desde la raíz, sin `..`"),
    ("evidence needs a non-empty list of file paths or patterns relative to the root", "`evidence` necesita al menos una ruta o un patrón desde la raíz"),
    ("evidence is for rules a capture or a video proves",
        "`evidence` es solo para reglas que se comprueban con una captura o un vídeo"),
    ("assets needs a non-empty list of paths or globs relative to the root, without `..`", "`assets` necesita al menos una ruta o un patrón desde la raíz, sin `..`"),
    ("`%1` and `%2` differ only by letter case: their ledger files would be one file on a file system that ignores case",
        "`%1` y `%2` solo se distinguen por las mayúsculas: sus resultados acabarían en el mismo fichero en un disco que no las distingue"),
    ("`%1` is already declared at %2", "`%1` ya está declarado en %2"),
    // Links between components and decisions.
    ("a component does not depend on itself", "un componente no depende de sí mismo"),
    ("`%1` is already in `depends`", "`%1` ya está en `depends`"),
    ("`%1` belongs to `%2`: add `%3` to `depends` in the component's TOML file (%4)",
        "`%1` pertenece a `%2`: añade `%3` a `depends` en el fichero TOML del componente (%4)"),
    ("there is no component `%1` (known: )", "no existe el componente `%1`"),
    ("there is no component `%1` (known: %2)", "no existe el componente `%1` (los que hay: %2)"),
    ("`[[%1]]` names nothing declared in `%2`", "`[[%1]]` no nombra nada declarado en `%2`"),
    ("`rests on %1` names no decision", "`rests on %1` no nombra ninguna decisión"),
    ("`applies to %1` names no decision", "`applies to %1` no nombra ninguna decisión"),
    ("rests on expects quoted decision identifiers", "`rests on` lleva identificadores de decisiones entre comillas"),
    ("rests on expects a nonempty list of quoted decision identifiers", "`rests on` necesita al menos una decisión, con su identificador entre comillas"),
    ("repeated decision `%1`", "la decisión `%1` está repetida"),
    ("applies to expects a quoted decision identifier", "`applies to` lleva el identificador de una decisión entre comillas"),
    ("applies to expects one quoted decision identifier", "`applies to` lleva el identificador de una sola decisión entre comillas"),
    ("a convention applies to one decision: write one `Applies to:` line", "una convención se aplica a una sola decisión: escribe una única línea `Applies to:`"),
    ("ADR `%1` requires a nonblank title and body", "la decisión `%1` necesita un título y un texto"),
    ("ADR `%1` supersedes unknown decision `%2`", "la decisión `%1` sustituye a `%2`, que no existe"),
    ("ADR `%1` cannot supersede itself", "la decisión `%1` no puede sustituirse a sí misma"),
    ("ADR `%1` cannot supersede `%2` because it is already superseded", "la decisión `%1` no puede sustituir a `%2`, que ya está sustituida"),
    ("ADR `%1` cannot supersede `%2` because it is already rejected", "la decisión `%1` no puede sustituir a `%2`, que está rechazada"),
    ("ADR `%1` conflicts with `%2`: both replace `%3`", "la decisión `%1` choca con `%2`: las dos sustituyen a `%3`"),
    ("cyclic ADR replacement at `%1`", "las decisiones se sustituyen en círculo en `%1`"),
    ("supersedes expects one decision identifier", "`supersedes` lleva el identificador de una sola decisión"),
    ("an ADR supersedes at most one decision", "una decisión sustituye como mucho a otra"),
    ("an ADR identifier must be kebab-case: it is the file's name", "el nombre del fichero de una decisión lleva solo minúsculas, números y guiones: es su identificador"),
    ("an ADR belongs to the one feature beside its `adr` folder, or names its component in the front matter: `component: <id>`",
        "una decisión pertenece al único `.feature` que hay junto a su carpeta `adr`, o dice su componente en la cabecera: `component: <id>`"),
    ("an ADR starts with front matter: a `---` line, `title: …`, and a `---` line", "una decisión empieza con una cabecera: una línea `---`, `title: …` y otra línea `---`"),
    ("front matter lines are `key: value`", "las líneas de la cabecera se escriben `key: value`"),
    ("front matter `%1`: an ADR holds `title`, `supersedes` and `component`", "`%1` no va en la cabecera: una decisión lleva `title`, `supersedes` y `component`"),
    ("header `%1`: an ADR holds `title`, `supersedes` and `component`", "`%1` no va en la cabecera `+++`: una decisión lleva `title`, `supersedes` y `component`"),
    ("the front matter is never closed with a `---` line", "a la cabecera le falta la línea `---` que la cierra"),
    ("the header is never closed with a `+++` line", "a la cabecera le falta la línea `+++` que la cierra"),
    // State machines.
    ("`%1` is not a valid machine name: use a type name like `Plan`", "`%1` no vale como nombre de máquina de estados: usa uno como `Plan`"),
    ("`%1` is not a valid state name: use kebab-case", "`%1` no vale como nombre de estado: usa minúsculas y guiones"),
    ("`%1` is not a valid event name: use kebab-case", "`%1` no vale como nombre de evento: usa minúsculas y guiones"),
    ("`verify` lists distinct method names", "`verify` lleva nombres de métodos sin repetir"),
    ("`verify` lists what proves the events of a machine: the extension that runs their tests",
        "`verify` dice qué comprueba los eventos de una máquina de estados: la extensión que ejecuta sus pruebas"),
    ("`%1` is no installed extension and no `[runner.%2]`: leave `verify` out when only one thing runs the tests",
        "`%1` no es una extensión instalada ni hay `[runner.%2]`: quita `verify` cuando solo una cosa ejecuta las pruebas"),
    ("machine `%1` needs `verify = [...]`: the methods that prove its events", "a la máquina de estados `%1` le falta `verify = [...]`: los métodos que comprueban sus eventos"),
    ("`%1` is a judgment: a machine's events are proved by tests",
        "`%1` es un juicio: los eventos de una máquina de estados se comprueban con pruebas"),
    ("rule `%1` does not say what runs its tests, and the project has %2: name one in a tag of the scenario or its feature",
        "la regla `%1` no dice qué ejecuta sus pruebas, y el proyecto tiene %2: pon uno en una etiqueta del escenario o de su `Feature`"),
    ("rule `%1` has its tests run by `%2` and by `%3`: one runs them, so split it in two",
        "la regla `%1` tiene sus pruebas en `%2` y en `%3`: las ejecuta uno solo, así que divídela en dos"),
    ("machine `%1` does not say what runs its tests, and the project has %2: name one in `verify`",
        "la máquina de estados `%1` no dice qué ejecuta sus pruebas, y el proyecto tiene %2: pon uno en `verify`"),
    ("machine `%1` has its tests run by `%2` and by `%3`: one runs them, so split it in two",
        "la máquina de estados `%1` tiene sus pruebas en `%2` y en `%3`: las ejecuta uno solo, así que divídela en dos"),
    ("extension `%1` offers %2 capabilities: an extension offers one, so what runs a rule's tests is said by its name",
        "la extensión `%1` ofrece %2 capacidades: una extensión ofrece una sola, y así su nombre dice qué ejecuta las pruebas de una regla"),
    ("`%1` is an installed extension and `[runner.%2]` runs `%3`: leave `path` out, or give the runner another name",
        "`%1` es una extensión instalada y `[runner.%2]` ejecuta `%3`: quita `path` o ponle otro nombre al `runner`"),
    ("state `%1` is declared twice", "el estado `%1` está declarado dos veces"),
    ("states are listed as `states = [\"a*\", \"b\", \"c!\"]` (* initial, ! final)", "los estados se escriben `states = [\"a*\", \"b\", \"c!\"]` (* inicial, ! final)"),
    ("a transition is `{ event = \"…\", from = [\"…\"], to = \"…\" }`", "una transición se escribe `{ event = \"…\", from = [\"…\"], to = \"…\" }`"),
    ("a transition is `{ event = \"…\", from = [\"…\"], to = \"…\", guard = \"…\" }`: the guard is optional",
        "una transición se escribe `{ event = \"…\", from = [\"…\"], to = \"…\", guard = \"…\" }`: `guard` es opcional"),
    ("a machine holds `verify`, `states` and `transitions`", "una máquina de estados lleva `verify`, `states` y `transitions`"),
    ("machine `%1` needs `states = […]`", "a la máquina de estados `%1` le falta `states = […]`"),
    ("machine `%1` has no initial state: mark one with `*`", "la máquina de estados `%1` no tiene estado inicial: marca uno con `*`"),
    ("`%1` is not a state of `%2`", "`%1` no es un estado de `%2`"),
    ("`%1` is final (`!`) and cannot have transitions out", "`%1` es un estado final (`!`) y no puede tener transiciones de salida"),
    ("`%1` from `%2` is declared twice with the same guard", "`%1` desde `%2` está declarado dos veces con el mismo `guard`"),
    // Boundaries.
    ("a boundary has one kebab-case identifier", "el identificador de una frontera lleva solo minúsculas, números y guiones"),
    ("consumer `%1` of boundary `%2` names no component: quote an outside consumer", "el consumidor `%1` de la frontera `%2` no es ningún componente: si es externo, escríbelo entre comillas"),
    ("writer `%1` of boundary `%2` names no component", "`%1`, que escribe en la frontera `%2`, no es ningún componente"),
    ("`%1` crosses boundary `%2` twice", "`%1` cruza dos veces la frontera `%2`"),
    ("`%1` is not a property of a boundary, or its value is not valid: title and compatibility are text, consumers a list of components or quoted outside consumers, operations, events and data lists of kebab-case names, writers a list of components, contract a quoted relative path",
        "`%1` no es una propiedad de una frontera, o su valor no es válido: title y compatibility son texto; consumers, una lista de componentes o de consumidores externos entre comillas; operations, events y data, listas de nombres en minúsculas y guiones; writers, una lista de componentes; contract, una ruta relativa entre comillas"),
    ("`%1` of boundary `%2` is empty or malformed", "`%1` de la frontera `%2` está vacío o mal escrito"),
    ("boundary `%1` needs `%2`", "a la frontera `%1` le falta `%2`"),
    ("boundary `%1` says what crosses it: give operations, events or data", "la frontera `%1` tiene que decir qué la cruza: operations, events o data"),
    ("boundary `%1` has writers but no data for them to write", "la frontera `%1` tiene `writers` pero ningún `data` que escribir"),
    ("crosses needs a non-empty list of quoted `boundary/name` or `component/boundary/name`", "`crosses` necesita al menos un `boundary/name` o `component/boundary/name` entre comillas"),
    ("`%1` is not `boundary/name` or `component/boundary/name`", "`%1` no tiene la forma `boundary/name` ni `component/boundary/name`"),
    ("`%1` names no operation, event or data of a boundary", "`%1` no es una operación, un evento ni un dato de ninguna frontera"),
    // Warnings.
    ("tag `@%1` says nothing of how the rule is proved, and `@%2` does: a typo? any other tag is not Probata's",
        "la etiqueta `@%1` no dice cómo se comprueba la regla, y `@%2` sí: ¿es una errata? Probata no lee ninguna otra etiqueta"),
    ("`%1:` is not a key of a description, and `%2:` is: a typo? any other line is prose",
        "`%1:` no es una clave de una descripción, y `%2:` sí: ¿es una errata? Cualquier otra línea es texto"),
    ("state `%1` of `%2` cannot be reached from an initial state", "al estado `%1` de `%2` no se llega desde ningún estado inicial"),
    ("state `%1` of `%2` has no way out and is not final (`!`)", "el estado `%1` de `%2` no tiene salida y no es final (`!`)"),
    ("`depends on %1` is never used: nothing here cites it", "`depends on %1` no se usa: aquí nada lo cita"),
    ("rule `%1` rests on `%2`, which is superseded: rest on `%3` instead", "la regla `%1` se apoya en `%2`, que está sustituida: apóyala en `%3`"),
    ("rule `%1` rests on `%2`, which is superseded", "la regla `%1` se apoya en `%2`, que está sustituida"),
    ("convention `%1` applies to `%2`, which is superseded: apply it to `%3` instead", "la convención `%1` se aplica a `%2`, que está sustituida: aplícala a `%3`"),
    ("convention `%1` applies to `%2`, which is superseded", "la convención `%1` se aplica a `%2`, que está sustituida"),
    ("convention `%1` applies to `%2`, and no rule rests on it: it has nothing to check and cannot pass",
        "la convención `%1` se aplica a `%2`, y ninguna regla se apoya en esa decisión: no tiene nada que comprobar y no puede pasar"),
    ("term `%1` is cited by no `[[%2]]`: say where it applies, or drop it", "ningún `[[%2]]` cita el término `%1`: di dónde se aplica o quítalo"),
    ("boundary `%1` declares %2 `%3`, but no rule crosses it: add `Crosses: %4` to the description of the scenario that promises it",
        "la frontera `%1` declara `%3`, pero ninguna regla lo cruza: añade `Crosses: %4` a la descripción del escenario que lo promete"),
    ("`%1` has %2 lines and its `implements:` marks bind it whole: any edit reopens everything that cites it; put each mark under the heading of the section it implements",
        "`%1` tiene %2 líneas y sus marcas `implements:` lo abarcan entero: cualquier cambio obliga a validar de nuevo todo lo que lo cita; pon cada marca bajo el título de la sección que implementa"),
    ("methods `%1` and `%2` run `%3` with the same settings: each pass runs the same tests twice; verify the rules with one of them",
        "los métodos `%1` y `%2` ejecutan `%3` con los mismos ajustes: cada pasada repite las mismas pruebas; comprueba las reglas con uno solo"),
    // Limits.
    ("component `%1` has %2 rules (at most %3) and %4 files that say `implements:` it (at most %5), and each merge that changes it on both sides needs a complete run; %6",
        "el componente `%1` tiene %2 reglas (como mucho %3) y %4 ficheros que dicen `implements:` de él (como mucho %5), y cada fusión que lo cambia en los dos lados necesita una ejecución completa: divídelo en componentes más pequeños"),
    ("component `%1` has %2 rules (at most %3), and each merge that changes it on both sides needs a complete run; %4",
        "el componente `%1` tiene %2 reglas (como mucho %3), y cada fusión que lo cambia en los dos lados necesita una ejecución completa: divídelo en componentes más pequeños"),
    ("component `%1` has %2 files that say `implements:` it (at most %3), and each merge that changes it on both sides needs a complete run; %4",
        "el componente `%1` tiene %2 ficheros que dicen `implements:` de él (como mucho %3), y cada fusión que lo cambia en los dos lados necesita una ejecución completa: divídelo en componentes más pequeños"),
    ("component `%1` has %2 files that say `implements:` it or one of its rules, and at most %3 are allowed: split it into components that each own part of the code",
        "el componente `%1` tiene %2 ficheros que dicen `implements:` de él o de una de sus reglas, y se admiten como mucho %3: divídelo en componentes que lleven cada uno una parte del código"),
    ("`%1` is an input of %2 components (%3), and at most %4 are allowed: each component should own the files it reads; a file every component needs is a tool of a runner, declared in `probata.toml`",
        "de `%1` dependen %2 componentes (%3), y se admiten como mucho %4: cada componente debería tener los ficheros que lee; uno que todos necesitan es una herramienta de un `runner` y se declara en `probata.toml`"),
    ("rule `%1` is judged but no file says `implements: %2`, nor does one for a parent rule: its judgment would rest on all the code of `%3`; mark the files that implement it",
        "la regla `%1` se comprueba con un juicio, pero ningún fichero dice `implements: %2` ni el de una regla superior: su juicio dependería de todo el código de `%3`; marca los ficheros que la implementan"),
];

#[cfg(test)]
mod tests {
    use super::*;

    // spec: task-specs-screen/spec-editor/every-sentence-of-probata
    #[test]
    fn each_problem_finds_its_own_spanish_with_the_names_and_the_words_of_the_language() {
        let mut sayings = std::collections::BTreeSet::new();
        for (english, spanish) in PROBLEMS {
            assert!(sayings.insert(spanish), "two sentences share a Spanish one: {spanish}");
            for word in english.split('`').skip(1).step_by(2) {
                assert!(spanish.contains(word), "{spanish} lost {word}");
            }
            let names: Vec<String> = (1..=english.matches('%').count()).map(|n| format!("name-{n}")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let said = fill(english, &names);
            assert_eq!(known_problem(&said), Some(fill(spanish, &names)), "{said}");
        }
    }

    // spec: task-specs-screen/spec-editor/every-sentence-of-probata
    #[test]
    fn the_english_error_of_another_reader_is_left_out() {
        for (said, spanish) in [
            ("cannot read: Permission denied (os error 13)", "el fichero no se puede leer"),
            ("Permission denied (os error 13)", "un fichero del paquete no se puede leer (error 13 del sistema)"),
            ("not valid TOML: expected `=`", "el fichero no se puede leer desde aquí: el TOML no es válido"),
            ("extensions/bazel/extension.json: missing field `name`", "el fichero extensions/bazel/extension.json no se puede leer"),
        ] {
            assert_eq!(known_problem(said).as_deref(), Some(spanish));
        }
    }

    #[test]
    fn a_problem_keeps_the_names_and_the_words_of_the_language() {
        let said = "rule `partial-refunds/part` needs a `then`";
        assert_eq!(problem("P113", said, Lang::Es), "a la regla `partial-refunds/part` le falta un `then`");
        assert_eq!(problem("P113", said, Lang::En), said);
    }

    // spec: task-specs-screen/spec-editor/sentence-without-spanish
    #[test]
    fn a_problem_without_spanish_says_its_code() {
        assert_eq!(problem("P999", "something new", Lang::Es), "Probata señala un error en esta línea (P999)");
    }

    // spec: task-specs-screen/spec-editor/every-sentence-of-probata
    #[test]
    fn a_completion_says_what_it_is() {
        for (said, spanish) in [
            ("runs the tests", "ejecuta las pruebas"), ("judgment", "juicio"), ("reminder for a person", "recordatorio para una persona"), ("keyword", "palabra clave"), ("component", "componente"), ("rule", "regla"),
            ("term", "término"), ("machine", "máquina de estados"), ("transition", "transición"),
            ("decision: Hold the payment", "decisión: Hold the payment"), ("operations of boundary api", "operaciones de la frontera api"),
            ("events of boundary api", "eventos de la frontera api"), ("data of boundary api", "datos de la frontera api"),
        ] {
            assert_eq!(completion(said, Lang::Es).as_deref(), Some(spanish));
            assert_eq!(completion(said, Lang::En).as_deref(), Some(said));
        }
        assert_eq!(completion("something new", Lang::Es), None);
    }

    // spec: task-specs-screen/spec-editor/every-sentence-of-probata
    #[test]
    fn an_explanation_keeps_the_text_of_the_specs() {
        for (said, spanish) in [
            ("**ADR** `billing/hold` (accepted)\n\nHold the payment", "**Decisión** `billing/hold` (aceptada)\n\nHold the payment"),
            ("**rule** `billing/full`\n\nRefund in full\n\n**then** paid\n\n**verify** unit", "**Regla** `billing/full`\n\nRefund in full\n\n**then** paid\n\n**se comprueba con** unit"),
            ("**state** `open` of machine `billing/Order`", "**Estado** `open` de la máquina de estados `billing/Order`"),
            ("**judgment** `capture`\n\nJudgment: capture judged by agent. Record it with `probata judge --method capture --by agent`.",
                "**Juicio** `capture`\n\nJuicio de una captura, a cargo de un agente. Se registra con `probata judge --method capture --by agent`."),
            ("**judgment** `capture`\n\nJudgment: video judged by person. Record it with `x`.", "**Juicio** `capture`\n\nJuicio de un vídeo, a cargo de una persona. Se registra con `x`."),
            ("**judgment** `capture`\n\nJudgment: agent judged by agent. Record it with `x`.", "**Juicio** `capture`\n\nJuicio, a cargo de un agente. Se registra con `x`."),
            ("**runs the tests** `unit`\n\nRunner: `tools/unit`", "**Ejecuta las pruebas** `unit`\n\nPrograma que lo ejecuta: `tools/unit`"),
            ("**reminder for a person** `manual`\n\nManual reminder. No recorded verdict.", "**Recordatorio para una persona** `manual`\n\nRecordatorio manual, sin resultado registrado."),
            ("**ADR** `billing/hold` (superseded)\n\nHold the payment", "**Decisión** `billing/hold` (sustituida)\n\nHold the payment"),
            ("**term** `billing/part`\n\nA part", "**Término** `billing/part`\n\nA part"),
            ("**machine** `billing/Order`\n\nopen*, paid!", "**Máquina de estados** `billing/Order`\n\nopen*, paid!"),
            ("**transition** `billing/Order/pay`\n\n`open -> paid`", "**Transición** `billing/Order/pay`\n\n`open -> paid`"),
            ("**runs the tests** `unit`\n\nNot installed.", "**Ejecuta las pruebas** `unit`\n\nSin instalar."),
        ] {
            assert_eq!(explanation(said, Lang::Es).as_deref(), Some(spanish));
            assert_eq!(explanation(said, Lang::En).as_deref(), Some(said));
        }
    }
}
