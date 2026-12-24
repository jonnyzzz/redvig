; C. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(preproc_include path: [(string_literal) (system_lib_string)] @path)

(function_definition body: (_) @body) @def @scope
(declaration) @def
(type_definition) @def
(field_declaration) @def
(parameter_declaration) @param
(struct_specifier name: (type_identifier) @name.struct body: (_) @body) @def
(union_specifier name: (type_identifier) @name.union body: (_) @body) @def
(enum_specifier name: (type_identifier) @name.enum body: (_) @body) @def
(type_definition type: (_ body: (_) @body))
(enumerator name: (identifier) @name.constant) @def
(preproc_def name: (identifier) @name.macro) @def
(preproc_function_def name: (identifier) @name.macro value: (_)? @body) @def @scope
(preproc_params (identifier) @local)
(init_declarator value: (initializer_list) @body)

; A declarator nests pointers, arrays, and functions around the name.
(function_declarator declarator: (identifier) @name.function)
(_ declarator: (identifier) @name.variable)
(_ declarator: (field_identifier) @name.field)
(_ declarator: (type_identifier) @name.type)

((storage_class_specifier) @private (#eq? @private "static"))

[
  (compound_statement)
  (for_statement)
] @scope

(call_expression function: (identifier) @call)
(call_expression function: (field_expression field: (field_identifier) @call.member))
(type_identifier) @type.member
(field_identifier) @other.member
(preproc_ifdef name: (identifier) @other.member)
(preproc_defined (identifier) @other.member)
(identifier) @other
