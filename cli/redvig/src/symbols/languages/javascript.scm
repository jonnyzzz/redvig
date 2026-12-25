; JavaScript. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(import_statement source: (string (string_fragment) @path))
(export_statement source: (string (string_fragment) @path))
((call_expression function: (identifier) @_require arguments: (arguments . (string (string_fragment) @path) .))
  (#eq? @_require "require"))
(call_expression function: (import) arguments: (arguments . (string (string_fragment) @path)))
(import_specifier name: (identifier) @import.member)
(import_specifier alias: (identifier) @import.member)
(import_clause (identifier) @import.member)
(namespace_import (identifier) @import.member)

(class_declaration name: (identifier) @name.class body: (_) @body) @def
(class name: (identifier) @name.class body: (_) @body) @def
(class_heritage [(identifier) @inherit (member_expression property: (property_identifier) @inherit)])
((method_definition name: (property_identifier) @name.constructor) (#eq? @name.constructor "constructor"))
(method_definition name: [(property_identifier) (private_property_identifier)] @name.method body: (_) @body) @def @scope
(field_definition property: [(property_identifier) (private_property_identifier)] @name.field) @def
(function_declaration name: (identifier) @name.function body: (_) @body) @def @scope
(generator_function_declaration name: (identifier) @name.function body: (_) @body) @def @scope
(variable_declarator
  name: (identifier) @name.function
  value: [(arrow_function body: (_) @body) (function_expression body: (_) @body) (generator_function body: (_) @body)])
(variable_declarator) @def
(variable_declarator name: (identifier) @name.variable)
; In a pattern, at any depth: a variable, a parameter, or in `({ size } = shop)` what is there already.
(shorthand_property_identifier_pattern) @use
(shorthand_property_identifier_pattern) @name.variable
(pair_pattern value: (identifier) @name.variable)
(array_pattern (identifier) @name.variable)
(rest_pattern (identifier) @name.variable)
(assignment_pattern left: (identifier) @name.variable)
(assignment_expression left: [(object_pattern) (array_pattern)] @assigned)
(for_in_statement !kind left: [(object_pattern) (array_pattern)] @assigned)
(variable_declarator value: [(object) (array)] @body)
; `Shop.open = function`, `Shop.prototype.sell = () =>`, `exports.close = function`, `module.exports.close = function`
((assignment_expression left: (member_expression object: (identifier) @owner property: (property_identifier) @name.method) right: [(arrow_function body: (_) @body) (function_expression body: (_) @body)]) @def
  (#not-eq? @owner "exports"))
((assignment_expression left: (member_expression object: (identifier) @_exports property: (property_identifier) @name.function) right: [(arrow_function body: (_) @body) (function_expression body: (_) @body)]) @def
  (#eq? @_exports "exports"))
((assignment_expression left: (member_expression object: (member_expression object: (identifier) @owner property: (property_identifier) @_prototype) property: (property_identifier) @name.method) right: [(arrow_function body: (_) @body) (function_expression body: (_) @body)]) @def
  (#eq? @_prototype "prototype"))
((assignment_expression left: (member_expression object: (member_expression property: (property_identifier) @_exports) property: (property_identifier) @name.function) right: [(arrow_function body: (_) @body) (function_expression body: (_) @body)]) @def
  (#eq? @_exports "exports"))
(pair key: (property_identifier) @name.method value: [(arrow_function body: (_) @body) (function_expression body: (_) @body)]) @def

[
  (statement_block)
  (function_expression)
  (arrow_function)
  (generator_function)
  (for_statement)
  (for_in_statement)
  (catch_clause)
] @scope
(variable_declaration) @hoisted
(function_declaration body: (_) @function)
(generator_function_declaration body: (_) @function)
(function_expression body: (_) @function)
(generator_function body: (_) @function)
(arrow_function body: (_) @function)
(method_definition body: (_) @function)
(class_static_block body: (_) @function)
(function_expression name: (identifier) @local)
(formal_parameters (identifier) @local)
(arrow_function parameter: (identifier) @local)
(catch_clause parameter: (identifier) @local)
(for_in_statement kind: _ left: (identifier) @local)

(call_expression function: (identifier) @call)
(call_expression function: (member_expression property: [(property_identifier) (private_property_identifier)] @call.member))
(new_expression constructor: [(identifier) @call (member_expression property: (property_identifier) @call.member)])
[(property_identifier) (private_property_identifier)] @other.member
(shorthand_property_identifier) @other.member
(statement_identifier) @ignore
(ERROR) @doubt
(identifier) @other

; What each import makes a name mean.
(import_statement source: (string (string_fragment) @bind.from)) @bind
(import_clause (identifier) @bind @bind.item)
(import_specifier name: (identifier) @bind.item) @bind
(import_specifier alias: (identifier) @bind.name)
(namespace_import (identifier) @bind @bind.name)
((variable_declarator name: (identifier) @bind.name value: (call_expression function: (identifier) @_require arguments: (arguments . (string (string_fragment) @bind.from) .))) @bind
  (#eq? @_require "require"))
