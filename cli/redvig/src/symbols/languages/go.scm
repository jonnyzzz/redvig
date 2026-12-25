; Go. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(import_spec path: (interpreted_string_literal (interpreted_string_literal_content) @path.member))
(import_spec name: (package_identifier) @import.member)
(package_clause (package_identifier) @package @ignore)
(package_identifier) @other.member
((identifier) @ignore (#eq? @ignore "_"))

(function_declaration name: (identifier) @name.function) @def @scope
(function_declaration body: (_) @body)
(method_declaration
  receiver: (parameter_list (parameter_declaration type: [
    (type_identifier) @owner
    (generic_type type: (type_identifier) @owner)
    (pointer_type [(type_identifier) @owner (generic_type type: (type_identifier) @owner)])
  ]))
  name: (field_identifier) @name.method) @def @scope
(method_declaration body: (_) @body)

(type_spec name: (type_identifier) @name.struct type: (struct_type (field_declaration_list) @body)) @def
(type_spec name: (type_identifier) @name.interface type: (interface_type "{" @body)) @def
(type_spec name: (type_identifier) @name.type)
(type_spec) @def
(type_alias name: (type_identifier) @name.type) @def
(field_declaration name: (field_identifier) @name.field) @def
(field_declaration !name type: [
  (type_identifier) @inherit
  (generic_type type: (type_identifier) @inherit)
  (qualified_type name: (type_identifier) @inherit)
  (pointer_type [(type_identifier) @inherit (qualified_type name: (type_identifier) @inherit)])
])
(method_elem name: (field_identifier) @name.method) @def
(interface_type (type_elem . (type_identifier) @inherit .))

(source_file (const_declaration (const_spec (identifier) @name.constant) @def))
(const_spec (identifier) @local)
(var_spec name: (identifier) @name.variable) @def

; Only its package can use a small name.
((function_declaration name: (identifier) @private) (#match? @private "^[\\p{Ll}_]"))
((method_declaration name: (field_identifier) @private) (#match? @private "^[\\p{Ll}_]"))
((method_elem name: (field_identifier) @private) (#match? @private "^[\\p{Ll}_]"))
((type_spec name: (type_identifier) @private) (#match? @private "^[\\p{Ll}_]"))
((type_alias name: (type_identifier) @private) (#match? @private "^[\\p{Ll}_]"))
((field_declaration name: (field_identifier) @private) (#match? @private "^[\\p{Ll}_]"))
((const_spec (identifier) @private) (#match? @private "^[\\p{Ll}_]"))
((var_spec name: (identifier) @private) (#match? @private "^[\\p{Ll}_]"))

[
  (block)
  (func_literal)
  (if_statement)
  (for_statement)
  (expression_switch_statement)
  (type_switch_statement)
  (expression_case)
  (type_case)
  (default_case)
  (communication_case)
] @scope
; The names in the type of a function, an interface method, or a result reach nothing.
[(function_type) (method_elem)] @scope
[(short_var_declaration) (var_spec) (const_spec) (receive_statement)] @after
(range_clause right: (_) @outside)
(type_switch_statement value: (_) @outside)
(parameter_declaration name: (identifier) @local)
(variadic_parameter_declaration name: (identifier) @local)
(type_spec type_parameters: (type_parameter_list (type_parameter_declaration name: (identifier) @ignore)))
(type_parameter_declaration name: (identifier) @local)
(short_var_declaration left: (expression_list (identifier) @local))
(range_clause left: (expression_list (identifier) @local) ":=")
(receive_statement left: (expression_list (identifier) @local) ":=")
(type_switch_statement alias: (expression_list (identifier) @local))

(call_expression function: (identifier) @call)
(call_expression function: (selector_expression field: (field_identifier) @call.member))
(call_expression function: (parenthesized_expression (identifier) @call))
(call_expression function: (type_instantiation_expression type: (type_identifier) @call.member))
(composite_literal type: [
  (type_identifier) @type.member
  (qualified_type name: (type_identifier) @type.member)
])
(keyed_element . (literal_element (identifier) @other.member))
(type_identifier) @type.member
(field_identifier) @other.member
[(blank_identifier) (label_name)] @ignore
(ERROR) @doubt
(identifier) @other

; What each import makes a name mean.
(import_spec !name path: (interpreted_string_literal (interpreted_string_literal_content) @bind.from @bind.name)) @bind
(import_spec name: (package_identifier) @bind.name path: (interpreted_string_literal (interpreted_string_literal_content) @bind.from)) @bind
