; Kotlin. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(package_header (identifier) @package) @skip
(import_header (identifier (simple_identifier) @import.member .) @path) @skip
(import_header (wildcard_import) @wildcard)
(import_alias (_) @ignore)

; The names of a constructor are known in the whole class.
(class_declaration "interface" (type_identifier) @name.interface) @def
(class_declaration "enum" (type_identifier) @name.enum) @def @scope
((class_declaration (modifiers (class_modifier) @_annotation) (type_identifier) @name.annotation) (#eq? @_annotation "annotation"))
(class_declaration "class" (type_identifier) @name.class) @def @scope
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
(property_declaration [
  (variable_declaration (simple_identifier) @name.variable)
  (multi_variable_declaration (variable_declaration (simple_identifier) @name.variable))
]) @def

[(class_body) (enum_class_body) (function_body)] @body
(modifiers (annotation) @annotation)
(modifiers (visibility_modifier) @private (#eq? @private "private"))

[
  (anonymous_function)
  (lambda_literal)
  (statements)
  (for_statement)
  (when_expression)
  (catch_block)
  (getter)
  (setter)
] @scope
(function_type_parameters (parameter . (simple_identifier) @ignore))
(parameter . (simple_identifier) @local)
(class_parameter (simple_identifier) @local . ":")
(variable_declaration (simple_identifier) @local)
(catch_block . (simple_identifier) @local)
(parameter_with_optional_type . (simple_identifier) @local)
(type_parameter (type_identifier) @ignore)
((simple_identifier) @ignore (#eq? @ignore "it"))

(delegation_specifier [
  (user_type (type_identifier) @inherit)
  (constructor_invocation (user_type (type_identifier) @inherit))
  (explicit_delegation (user_type (type_identifier) @inherit))
])
(call_expression . (simple_identifier) @call)
(call_expression . (navigation_expression (navigation_suffix (simple_identifier) @call.member) .))
(infix_expression (_) . (simple_identifier) @call.member . (_))
(type_identifier) @type.member
(navigation_suffix (simple_identifier) @other.member)
(callable_reference (_) (simple_identifier) @other.member .)
(value_argument . (simple_identifier) @other.member . "=")
[(simple_identifier) (interpolated_identifier)] @other
