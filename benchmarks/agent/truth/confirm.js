// Calls of useConfirmDialog(...) in the admin console whose options do not name continueButtonVariant.
// Usage: node confirm.js TYPESCRIPT FILE...
const ts = require(process.argv[2]), fs = require("fs");
for (const file of process.argv.slice(3)) {
  const source = ts.createSourceFile(file, fs.readFileSync(file, "utf8"), ts.ScriptTarget.Latest, true);
  const visit = (node) => {
    if (ts.isCallExpression(node) && node.expression.getText() === "useConfirmDialog") {
      const [options] = node.arguments;
      const place = `${file}:${source.getLineAndCharacterOfPosition(node.expression.getStart()).line + 1}`;
      if (!options || !ts.isObjectLiteralExpression(options) || options.properties.some(ts.isSpreadAssignment))
        console.error("read this one:", place);
      else if (!options.properties.some((p) => p.name && p.name.getText() === "continueButtonVariant")) console.log(place);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
}
