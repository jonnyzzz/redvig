// Truths for Kotlin from the PSI of the Kotlin compiler. FILES is a file with paths, one a line.
//   Kotlin.kt types FILES       each class or object: PATH<TAB>NAME<TAB>KIND<TAB>SUPERTYPES
//   Kotlin.kt getOrNull FILES   PATH:LINE of runCatching in runCatching(...).getOrNull()
import org.jetbrains.kotlin.cli.common.messages.MessageCollector
import org.jetbrains.kotlin.cli.jvm.compiler.EnvironmentConfigFiles
import org.jetbrains.kotlin.cli.jvm.compiler.KotlinCoreEnvironment
import com.intellij.openapi.util.Disposer
import com.intellij.psi.PsiErrorElement
import com.intellij.psi.util.PsiTreeUtil
import org.jetbrains.kotlin.config.CommonConfigurationKeys
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.psi.*
import java.io.File

fun main(args: Array<String>) {
  val configuration = CompilerConfiguration()
  configuration.put(CommonConfigurationKeys.MESSAGE_COLLECTOR_KEY, MessageCollector.NONE)
  configuration.put(CommonConfigurationKeys.MODULE_NAME, "truth")
  val environment = KotlinCoreEnvironment.createForProduction(Disposer.newDisposable(), configuration, EnvironmentConfigFiles.JVM_CONFIG_FILES)
  val factory = KtPsiFactory(environment.project, false)
  for (path in File(args[1]).readLines()) {
    val text = File(path).readText().replace("\r\n", "\n")
    val file = factory.createFile(text)
    if (PsiTreeUtil.findChildOfType(file, PsiErrorElement::class.java) != null) System.err.println("has an error: $path")
    if (args[0] == "types") {
      for (c in PsiTreeUtil.findChildrenOfType(file, KtClassOrObject::class.java)) {
        val supers = c.superTypeListEntries.mapNotNull { it.typeAsUserType?.referencedName }
        val kind = if (c is KtObjectDeclaration) (if (c.isObjectLiteral()) "ANONYMOUS" else "OBJECT") else if ((c as KtClass).isInterface()) "INTERFACE" else "CLASS"
        println("$path\t${c.name}\t$kind\t${supers.joinToString(",")}")
      }
    }
    else {
      for (q in PsiTreeUtil.findChildrenOfType(file, KtDotQualifiedExpression::class.java)) {
        val call = q.selectorExpression as? KtCallExpression ?: continue
        if (call.calleeExpression?.text != "getOrNull" || call.valueArguments.isNotEmpty()) continue
        var receiver: KtExpression? = q.receiverExpression
        if (receiver is KtDotQualifiedExpression) receiver = receiver.selectorExpression
        val run = receiver as? KtCallExpression ?: continue
        if (run.calleeExpression?.text != "runCatching") continue
        println("$path:${text.substring(0, run.calleeExpression!!.textRange.startOffset).count { it == '\n' } + 1}")
      }
    }
  }
}
