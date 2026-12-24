<!-- Adapted for redvig from MCP Steroid 0.102 (https://github.com/JetBrains/mcp-steroid), prompts/src/main/prompts,
     and modified. Copyright 2025-2026 Eugene Petrenko; Copyright 2025-2026 JetBrains. Apache License 2.0. -->
# Annotated code: Spring, JPA, and others

Find classes and methods by annotation, list HTTP endpoints, and read annotation values as resolved.

A text search for `@Entity` misses fully qualified names, finds comments, and does not see annotations of annotations. The
IDE resolves them.

## All classes with an annotation

```kotlin
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.search.searches.AnnotatedElementsSearch

val annotation = "org.springframework.stereotype.Service"
println(smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass(annotation, allScope())
        ?: return@smartReadAction "$annotation is not on the classpath of this project"
    AnnotatedElementsSearch.searchPsiClasses(type, projectScope()).findAll()
        .joinToString("\n") { "${it.qualifiedName}  ${it.containingFile.virtualFile.path}" }
})
```

`searchPsiMethods` and `searchPsiFields` find methods and fields. An old project has `javax.persistence.Entity`, a newer one
`jakarta.persistence.Entity`: "not on the classpath" tells which.

## HTTP endpoints of Spring controllers

```kotlin
import com.intellij.codeInsight.AnnotationUtil
import com.intellij.psi.JavaPsiFacade
import com.intellij.psi.PsiAnnotation
import com.intellij.psi.PsiModifierListOwner
import com.intellij.psi.search.searches.AnnotatedElementsSearch

val web = "org.springframework.web.bind.annotation"
val verbs = listOf("Get", "Post", "Put", "Delete", "Patch", "Request").map { "$web.${it}Mapping" }

fun paths(annotation: PsiAnnotation): List<String> =
    listOf("value", "path").flatMap { AnnotationUtil.arrayAttributeValues(annotation.findDeclaredAttributeValue(it)) }
        .mapNotNull { AnnotationUtil.getStringAttributeValue(it) }.ifEmpty { listOf("") }

println(smartReadAction {
    val facade = JavaPsiFacade.getInstance(project)
    val controllers = listOf("$web.RestController", "org.springframework.stereotype.Controller")
        .mapNotNull { facade.findClass(it, allScope()) }
        .flatMap { AnnotatedElementsSearch.searchPsiClasses(it, projectScope()).findAll() }.distinct()
    fun mapping(owner: PsiModifierListOwner) = AnnotationUtil.findAnnotation(owner, verbs, false)
    controllers.flatMap { controller ->
        val prefixes = mapping(controller)?.let(::paths) ?: listOf("")
        controller.methods.flatMap { method ->
            val annotation = mapping(method) ?: return@flatMap emptyList()
            val verb = annotation.qualifiedName!!.substringAfterLast('.').removeSuffix("Mapping").uppercase()
            prefixes.flatMap { prefix -> paths(annotation).map { "$verb $prefix$it  ${controller.name}.${method.name}" } }
        }
    }.sorted().joinToString("\n").ifEmpty { "no controllers" }
})
```

`getStringAttributeValue` also evaluates constants, such as `Paths.API + "/users"`.

## Annotations of one method

```kotlin
import com.intellij.psi.JavaPsiFacade

println(smartReadAction {
    val type = JavaPsiFacade.getInstance(project).findClass("demo.PoliteGreeter", projectScope()) ?: error("no such class")
    type.methods.joinToString("\n") { method ->
        method.name + ": " + method.annotations.joinToString { a ->
            a.qualifiedName + a.parameterList.attributes.joinToString(prefix = "(", postfix = ")") { it.text }
        }
    }
})
```
