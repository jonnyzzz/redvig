; Kotlin. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(package_header (qualified_identifier) @package) @skip
(import (qualified_identifier (identifier) @import.member .) @path) @skip
(import "*" @wildcard)
(import (identifier) @ignore)

; The names of a constructor are known in the whole class.
(class_declaration "interface" name: (identifier) @name.interface) @def
(class_declaration (enum_class_body)) @def @scope
(class_declaration name: (identifier) @name.enum (enum_class_body))
((class_declaration (modifiers (class_modifier) @_annotation) name: (identifier) @name.annotation) (#eq? @_annotation "annotation"))
(class_declaration "class" name: (identifier) @name.class) @def @scope
(object_declaration name: (identifier) @name.class) @def
; Without a name, what is inside belongs to the class around it.
(companion_object) @def
(companion_object name: (identifier) @name.class)
(object_literal) @def
(type_alias type: (identifier) @name.type) @def
(class_body (function_declaration name: (identifier) @name.method))
(enum_class_body (function_declaration name: (identifier) @name.method))
(function_declaration name: (identifier) @name.function) @def @scope
(secondary_constructor "constructor" @name.constructor (block)? @body) @def @scope
(enum_entry (identifier) @name.constant (class_body)? @body) @def
(class_parameter ["val" "var"] (identifier) @name.field . ":") @def
(class_body (property_declaration [
  (variable_declaration (identifier) @name.field)
  (multi_variable_declaration (variable_declaration (identifier) @name.field))
]))
(enum_class_body (property_declaration (variable_declaration (identifier) @name.field)))
(property_declaration [
  (variable_declaration (identifier) @name.variable)
  (multi_variable_declaration (variable_declaration (identifier) @name.variable))
]) @def

[(class_body) (enum_class_body) (function_body)] @body
(modifiers (annotation) @annotation)
(modifiers (visibility_modifier) @private (#eq? @private "private"))

[
  (anonymous_function)
  (lambda_literal)
  (block)
  (for_statement)
  (when_expression)
  (catch_block)
  (getter)
  (setter)
] @scope
(function_type_parameters (parameter (identifier) @ignore))
(parameter (identifier) @local)
(class_parameter (identifier) @local . ":")
(variable_declaration (identifier) @local)
(catch_block (identifier) @local)
(setter (identifier) @local)
(type_parameter (identifier) @ignore)
(return_expression label: (identifier) @ignore)
(this_expression (identifier) @ignore)
((identifier) @ignore (#any-of? @ignore "it" "null"))

(delegation_specifier [
  (user_type (identifier) @inherit)
  (constructor_invocation (user_type (identifier) @inherit))
  (explicit_delegation (user_type (identifier) @inherit))
])
(call_expression . (identifier) @call)
(call_expression . (navigation_expression (_) (identifier) @call.member .))
(infix_expression (_) . (identifier) @call.member . (_))
(user_type (identifier) @type.member)
(navigation_expression (_) (identifier) @other.member .)
(callable_reference (_) (identifier) @other.member .)
(value_argument (identifier) @other.member "=")
(identifier) @other
