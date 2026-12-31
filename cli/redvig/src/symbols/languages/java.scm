; Java. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(package_declaration [(scoped_identifier) (identifier)] @package @skip)
(import_declaration [(scoped_identifier name: (identifier) @import.member) (identifier) @import.member] @path) @parts
; The class in front of a static member.
(import_declaration "static" (scoped_identifier scope: [(scoped_identifier name: (identifier) @import.member) (identifier) @import.member]) . ";")
(import_declaration "static" @static)
(import_declaration (asterisk) @wildcard)

(class_declaration name: (identifier) @name.class body: (_) @body) @def
(interface_declaration name: (identifier) @name.interface body: (_) @body) @def
(enum_declaration name: (identifier) @name.enum body: (_) @body) @def
(record_declaration name: (identifier) @name.record body: (_) @body) @def
(record_declaration parameters: (formal_parameters (formal_parameter name: (identifier) @name.field) @def))
(annotation_type_declaration name: (identifier) @name.annotation body: (_) @body) @def
(annotation_type_element_declaration name: (identifier) @name.method) @def
(method_declaration name: (identifier) @name.method) @def @scope
(method_declaration body: (_) @body)
(constructor_declaration name: (identifier) @name.constructor body: (_) @body) @def @scope
(compact_constructor_declaration name: (identifier) @name.constructor body: (_) @body) @def @scope
(field_declaration declarator: (variable_declarator name: (identifier) @name.field)) @def
(constant_declaration declarator: (variable_declarator name: (identifier) @name.field)) @def
(enum_constant name: (identifier) @name.constant) @def
(enum_constant body: (_) @body)

(modifiers [(annotation) (marker_annotation)] @annotation)
(modifiers "private" @private)

[
  (block)
  (for_statement)
  (enhanced_for_statement)
  (lambda_expression)
  (catch_clause)
  (try_with_resources_statement)
  (switch_block_statement_group)
  (switch_rule)
  (if_statement)
  (while_statement)
  (ternary_expression)
  ; Not for variables: a field hides a parameter around its class.
  (class_body)
] @scope
(ternary_expression alternative: (_) @outside)
(enhanced_for_statement value: (_) @outside)
(formal_parameter name: (identifier) @local)
(spread_parameter (variable_declarator name: (identifier) @local))
(catch_formal_parameter name: (identifier) @local)
(local_variable_declaration declarator: (variable_declarator name: (identifier) @local))
(enhanced_for_statement name: (identifier) @local)
(resource name: (identifier) @local)
(lambda_expression parameters: (identifier) @local)
(inferred_parameters (identifier) @local)
(instanceof_expression name: (identifier) @local)
(type_pattern (identifier) @local)
(record_pattern_component (identifier) @local)

(superclass [
  (type_identifier) @inherit.member
  (generic_type (type_identifier) @inherit.member)
  (scoped_type_identifier (type_identifier) @inherit.member .)
  (generic_type (scoped_type_identifier (type_identifier) @inherit.member .))
])
(type_list [
  (type_identifier) @inherit.member
  (generic_type (type_identifier) @inherit.member)
  (scoped_type_identifier (type_identifier) @inherit.member .)
  (generic_type (scoped_type_identifier (type_identifier) @inherit.member .))
])
(method_invocation name: (identifier) @call.member)
(method_reference (_) (identifier) @call.member .)
(object_creation_expression type: [(type_identifier) @call.member (generic_type (type_identifier) @call.member)])
(annotation name: (identifier) @type.member)
(marker_annotation name: (identifier) @type.member)
(annotation name: (scoped_identifier name: (identifier) @type.member))
(marker_annotation name: (scoped_identifier name: (identifier) @type.member))
(element_value_pair key: (identifier) @other.member)
(type_identifier) @type.member
(field_access field: (identifier) @other.member)
(labeled_statement . (identifier) @ignore)
(break_statement (identifier) @ignore)
(continue_statement (identifier) @ignore)
(ERROR) @doubt
(identifier) @other

; What each import makes a name mean.
(import_declaration (scoped_identifier scope: (_) @bind.from name: (identifier) @bind.item) . ";") @bind
