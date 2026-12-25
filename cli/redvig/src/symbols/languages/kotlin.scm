; Kotlin. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(package_header (identifier) @package) @skip
(import_header (identifier (simple_identifier) @import.member .) @path) @parts
(import_header (wildcard_import) @wildcard)
(import_alias (_) @import.member)
; `it` is a package, too.
(import_header (identifier (simple_identifier) @other))

(class_declaration "interface" (type_identifier) @name.interface) @def
(class_declaration "enum" (type_identifier) @name.enum) @def
((class_declaration (modifiers (class_modifier) @_annotation) (type_identifier) @name.annotation) (#eq? @_annotation "annotation"))
(class_declaration "class" (type_identifier) @name.class) @def
(object_declaration (type_identifier) @name.class) @def
; Without a name, what is inside belongs to the class around it.
(companion_object) @def
(companion_object (type_identifier) @name.class)
(object_literal) @def
(type_alias (type_identifier) @name.type) @def
(class_body (function_declaration (simple_identifier) @name.method))
(enum_class_body (function_declaration (simple_identifier) @name.method))
(function_declaration (simple_identifier) @name.function) @def @scope
(secondary_constructor "constructor" @name.constructor "{"? @body) @def @scope
(enum_entry (simple_identifier) @name.constant (class_body)? @body) @def
(class_parameter (binding_pattern_kind) (simple_identifier) @name.field . ":") @def
(class_body (property_declaration [
  (variable_declaration (simple_identifier) @name.field)
  (multi_variable_declaration (variable_declaration (simple_identifier) @name.field))
]))
(enum_class_body (property_declaration (variable_declaration (simple_identifier) @name.field)))
; `f(object : A(), B { val size = 1 })`: the parser takes `B` for a call, and its members for variables.
(value_arguments (value_argument (object_literal)) . (value_argument (call_expression (call_suffix (annotated_lambda (lambda_literal (statements [
  (property_declaration (variable_declaration (simple_identifier) @name.field))
  (function_declaration (simple_identifier) @name.method)
])))))))
(property_declaration [
  (variable_declaration (simple_identifier) @name.variable)
  (multi_variable_declaration (variable_declaration (simple_identifier) @name.variable))
]) @def

[(class_body) (enum_class_body) (function_body)] @body
(modifiers (annotation) @annotation)
(modifiers (visibility_modifier) @private (#eq? @private "private"))

; `set(text) { ... }` in a function is a call.
(statements (setter "set" @call.member))
(statements (getter "get" @call.member))
(statements (setter (parameter_with_optional_type (simple_identifier) @other.member)))
[
  (anonymous_function)
  (lambda_literal)
  (statements)
  (control_structure_body)
  (for_statement)
  (when_expression)
  (catch_block)
  (getter)
  (setter)
  ; The names in the type of a function reach nothing.
  (function_type)
  ; Not for variables: a property hides a parameter around its class.
  (class_body)
  (enum_class_body)
] @scope
; `val size = size()`
[(property_declaration) (when_subject)] @after
(for_statement [(variable_declaration) (multi_variable_declaration)] . (_) @outside)
(function_value_parameters (parameter) . "=" . (_) @outside)
(parameter . (simple_identifier) @local)
; A parameter of a class without `val` ends with its properties, but a method can use an inherited property of this name:
; so no use is taken for the parameter.
(class_parameter (simple_identifier) @ignore . ":")
(variable_declaration (simple_identifier) @local)
(catch_block . (simple_identifier) @local)
(parameter_with_optional_type . (simple_identifier) @local)
(type_parameter (type_identifier) @ignore)

(delegation_specifier [
  (user_type (type_identifier) @inherit.member)
  (constructor_invocation (user_type (type_identifier) @inherit.member))
  (explicit_delegation (user_type (type_identifier) @inherit.member))
])
; A function can have the name of a variable.
(call_expression . (simple_identifier) @call.member)
(call_expression . (navigation_expression (navigation_suffix (simple_identifier) @call.member) .))
(infix_expression (_) . (simple_identifier) @call.member . (_))
((simple_identifier) @ignore (#eq? @ignore "it"))
(type_identifier) @type.member
(navigation_suffix (simple_identifier) @other.member)
(callable_reference (_) (simple_identifier) @other.member .)
(callable_reference . (simple_identifier) @other.member .)
(value_argument . (simple_identifier) @other.member . "=")
; `return@open` names the function, or the call around the lambda.
(jump_expression (label) @other.member)
(ERROR) @doubt
[(simple_identifier) (interpolated_identifier)] @other

; What each import makes a name mean.
(import_header (identifier) @bind.path .) @bind
(import_header (identifier) @bind.path . (import_alias (_) @bind.name)) @bind
