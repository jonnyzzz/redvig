; TypeScript, of .ts and of .tsx files. What the captures mean is in specs/cli/symbols.md, § A language.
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

(import_require_clause (identifier) @import.member source: (string (string_fragment) @path))

(class_declaration name: (type_identifier) @name.class body: (_) @body) @def
(abstract_class_declaration name: (type_identifier) @name.class body: (_) @body) @def
(class name: (type_identifier) @name.class body: (_) @body) @def
(class_declaration (decorator) @annotation)
(abstract_class_declaration (decorator) @annotation)
(interface_declaration name: (type_identifier) @name.interface body: (_) @body) @def
(enum_declaration name: (identifier) @name.enum body: (_) @body) @def
(enum_body name: [(property_identifier) @def @name.constant (string (string_fragment) @def @name.constant)])
(enum_assignment name: [(property_identifier) @name.constant (string (string_fragment) @name.constant)]) @def
(type_alias_declaration name: (type_identifier) @name.type) @def
(type_alias_declaration value: (object_type) @body)
(internal_module name: [(identifier) @name.module (nested_identifier property: (property_identifier) @name.module)]) @def
(module name: [(identifier) @name.module (nested_identifier property: (property_identifier) @name.module) (string (string_fragment) @name.module)]) @def
; `namespace N.M`: `N` is one as well.
(internal_module name: (nested_identifier object: [
  (identifier) @def.outer @name.module
  (member_expression object: (identifier) @def.outer @name.module property: (property_identifier) @def.outer @name.module)
]))
(internal_module body: (_) @body)
(module body: (_) @body)

(extends_clause value: [(identifier) @inherit (member_expression property: (property_identifier) @inherit)])
(extends_type_clause [
  (type_identifier) @inherit.member
  (nested_type_identifier name: (type_identifier) @inherit.member)
  (generic_type name: [(type_identifier) @inherit.member (nested_type_identifier name: (type_identifier) @inherit.member)])
])
(implements_clause [
  (type_identifier) @inherit.member
  (nested_type_identifier name: (type_identifier) @inherit.member)
  (generic_type name: [(type_identifier) @inherit.member (nested_type_identifier name: (type_identifier) @inherit.member)])
])

((method_definition name: (property_identifier) @name.constructor) (#eq? @name.constructor "constructor"))
(method_definition name: [(property_identifier) (private_property_identifier)] @name.method body: (_) @body) @def @scope
(method_signature name: [(property_identifier) (private_property_identifier)] @name.method) @def @scope
(abstract_method_signature name: [(property_identifier) (private_property_identifier)] @name.method) @def @scope
(public_field_definition name: [(property_identifier) (private_property_identifier)] @name.field) @def
(public_field_definition (decorator) @annotation)
(interface_body (property_signature name: (property_identifier) @name.field) @def)
(type_alias_declaration value: [
  (object_type (property_signature name: (property_identifier) @name.field) @def)
  (intersection_type (object_type (property_signature name: (property_identifier) @name.field) @def))
])
; `constructor(private store: Store)` declares a field of the class.
(required_parameter (accessibility_modifier) pattern: (identifier) @name.field) @def.outer
(required_parameter "readonly" pattern: (identifier) @name.field) @def.outer
((accessibility_modifier) @private (#eq? @private "private"))

(function_signature name: (identifier) @name.function) @def @scope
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

; Not every block: a variable in a namespace is there for others.
(statement_block (statement_block) @scope)
(program (statement_block) @scope)
(if_statement (statement_block) @scope)
(else_clause (statement_block) @scope)
(try_statement (statement_block) @scope)
(finally_clause (statement_block) @scope)
(while_statement (statement_block) @scope)
(do_statement (statement_block) @scope)
[
  (class_static_block)
  (function_expression)
  (arrow_function)
  (generator_function)
  (function_type)
  (constructor_type)
  (call_signature)
  (construct_signature)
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
(required_parameter pattern: (identifier) @local)
(optional_parameter pattern: (identifier) @local)
[(required_parameter name: (identifier) @ignore) (optional_parameter name: (identifier) @ignore)]
(index_signature name: (identifier) @ignore)
; `import('./s').Deep<Shape>` is an error to the grammar, with a parameter in it.
(ERROR (type_parameters (type_parameter name: (type_identifier) @type.member)))
(type_parameter name: (type_identifier) @ignore)
(arrow_function parameter: (identifier) @local)
(catch_clause parameter: (identifier) @local)
(for_in_statement kind: _ left: (identifier) @local)

(call_expression function: (identifier) @call)
(call_expression function: (member_expression property: [(property_identifier) (private_property_identifier)] @call.member))
; `await f<T>()` is read as `(await f)<T>()`.
(call_expression function: [
  (await_expression [(identifier) @call (member_expression property: [(property_identifier) (private_property_identifier)] @call.member)])
  (non_null_expression [(identifier) @call (member_expression property: [(property_identifier) (private_property_identifier)] @call.member)])
])
(new_expression constructor: [(identifier) @call (member_expression property: (property_identifier) @call.member)])
[(property_identifier) (private_property_identifier)] @other.member
(shorthand_property_identifier) @other.member
(statement_identifier) @ignore
; A variable is no type and no namespace: `shape: shape.Circle`.
(nested_type_identifier module: (identifier) @other.member)
(nested_type_identifier module: (nested_identifier object: (identifier) @other.member))
(type_identifier) @type.member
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
(import_require_clause (identifier) @bind.name source: (string (string_fragment) @bind.from)) @bind
