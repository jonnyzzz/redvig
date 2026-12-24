<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Structural search

Find code by its shape and types, in Java, Kotlin, Groovy, JavaScript, XML, and more.

A pattern is code with holes. `System.out.println('_x);` finds every such call, with any spaces and line breaks, and not in
comments. For plain words, `redvig rg` is faster.

```kotlin
import com.intellij.ide.highlighter.JavaFileType
import com.intellij.structuralsearch.MatchOptions
import com.intellij.structuralsearch.Matcher
import com.intellij.structuralsearch.plugin.util.CollectingMatchResultSink

val pattern = "'_out.println('_x);"
val options = MatchOptions().apply {
    fillSearchCriteria(pattern)
    setFileType(JavaFileType.INSTANCE)   // Kotlin: org.jetbrains.kotlin.idea.KotlinFileType.INSTANCE
    isRecursiveSearch = true
    isSearchInjectedCode = false
    scope = projectScope()               // or com.intellij.psi.search.LocalSearchScope(file)
}
readAction { Matcher.validate(project, options) }
val sink = CollectingMatchResultSink()
Matcher(project, options).findMatches(sink)

println("${sink.matches.size} matches")
readAction {
    sink.matches.take(50).mapNotNull { it.match }.map { element ->
        val file = element.containingFile
        val line = file.viewProvider.document!!.getLineNumber(element.textRange.startOffset) + 1
        "${file.virtualFile.path}:$line: ${element.text.lineSequence().first().take(120)}"
    }
}.forEach { println(it) }
```

Rules that this code follows:

1. **Validate first.** Without `Matcher.validate`, a wrong pattern gives no error and no matches.
2. **No read action around `findMatches`.** It takes its own, and can block for ever inside yours.
3. **Zero matches proves nothing yet.** Try the pattern on a file that has the code, with `LocalSearchScope`.
4. **`NoMatchFoundException`** means that the scope has no file of this language.

## Patterns

Write a hole as an apostrophe and a name: `'_x`. Every other name must be in the code as it is.

| Pattern | Finds |
|---|---|
| `foo('_x)` | a call with exactly one argument |
| `foo('_x*)` | with any number of arguments. Also `+`, `?`, `{2,5}` |
| `'_a.get()` | the expression anywhere |
| `'_a.get();` | only where it is a statement of its own |
| `if ('_c) { '_s*; }` | an `if` with any body |
| `class '_C implements '_I:*Greeter {}` | classes that implement `Greeter`, also through other types |
| `@Deprecated class '_C {}` | annotated classes |
| `try { '_t*; } catch ('_E '_e) { }` | an empty `catch` |

Conditions come after a colon, in `:[ ]`, joined with `&&`. `!` in front negates.

| Condition | Meaning |
|---|---|
| `'_x:[regex( get.* )]` | the text matches |
| `'_x:[exprtype( java\.lang\.String )]` | the expression has exactly this type |
| `'_x:[exprtype( *java\.lang\.Number )]` | this type or a subtype |
| `'_x:[exprtype( ~java\.util\.Optional<.*> )]` | the type matches a regex |
| `'_x:[script( "x.text.length() > 80" )]` | a Groovy condition on the PSI element |

- **The `~` matters.** Without it, `Optional<.*>` is compared as plain text and finds nothing.
- Write patterns with a backslash as a raw string: `"""'_o:[exprtype( ~java\.util\.Optional<.*> )].get()"""`.
- If you replace each hole by a plain name, the pattern must be valid code of the language.

## Kotlin

```kotlin
import com.intellij.structuralsearch.MatchOptions
import com.intellij.structuralsearch.Matcher
import com.intellij.structuralsearch.plugin.util.CollectingMatchResultSink
import org.jetbrains.kotlin.idea.KotlinFileType

val options = MatchOptions().apply {
    fillSearchCriteria("runCatching { '_body* }.onFailure { '_e -> '_handler* }")
    setFileType(KotlinFileType.INSTANCE)
    isRecursiveSearch = true
    isSearchInjectedCode = false
    scope = projectScope()
}
readAction { Matcher.validate(project, options) }
val sink = CollectingMatchResultSink()
Matcher(project, options).findMatches(sink)
println("${sink.matches.size} matches")
```

`var '_x = '_init` finds only `var`. For `val` too, write `var '_x:[_AlsoMatchVal( ENABLED )] = '_init`.

## Patterns that the IDE ships

```kotlin
import com.intellij.structuralsearch.StructuralSearchUtil

StructuralSearchUtil.getPredefinedTemplates()
    .filter { it.category.startsWith("Java") }
    .forEach { println("${it.category} | ${it.name} | ${it.matchOptions.searchPattern.replace("\n", " ")}") }
```

They show a hole as `$x$`, and keep its conditions apart from the text. In your own pattern, use `'_x`.
