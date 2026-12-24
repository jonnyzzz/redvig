; Python. What the captures mean is in specs/cli/symbols.md, § A language.
; Of two patterns that name the same node, the first one counts.

(import_statement name: (dotted_name) @path)
(import_statement name: (aliased_import name: (dotted_name) @path))
(import_from_statement module_name: (_) @path)
(import_from_statement (wildcard_import) @wildcard)
(import_from_statement module_name: (dotted_name (identifier) @ignore))
(import_from_statement module_name: (relative_import (dotted_name (identifier) @ignore)))
(import_from_statement name: (dotted_name (identifier) @import.member))
(import_from_statement name: (aliased_import name: (dotted_name (identifier) @import.member)))
(import_statement name: (dotted_name (identifier) @import.member .))
(import_statement name: (aliased_import name: (dotted_name (identifier) @import.member .)))
(aliased_import alias: (identifier) @ignore)
(dotted_name (identifier) @ignore)

(class_definition name: (identifier) @name.class body: (_) @body) @def
(class_definition superclasses: (argument_list [(identifier) @inherit (attribute attribute: (identifier) @inherit)]))
(class_definition body: (block [
  (function_definition name: (identifier) @name.method)
  (decorated_definition definition: (function_definition name: (identifier) @name.method))
]))
(function_definition name: (identifier) @name.function body: (_) @body) @def @scope.whole
(class_definition body: (block (expression_statement (assignment left: [
  (identifier) @name.field
  (pattern_list (identifier) @name.field)
]))))
(expression_statement (assignment left: [
  (identifier) @name.variable
  (pattern_list (identifier) @name.variable)
  (tuple_pattern (identifier) @name.variable)
]) @def)

[(lambda) (list_comprehension) (set_comprehension) (dictionary_comprehension) (generator_expression)] @scope.whole
(parameters [
  (identifier) @local
  (typed_parameter . (identifier) @local)
  (default_parameter name: (identifier) @local)
  (typed_default_parameter name: (identifier) @local)
  (list_splat_pattern (identifier) @local)
  (dictionary_splat_pattern (identifier) @local)
])
(typed_parameter [(list_splat_pattern (identifier) @local) (dictionary_splat_pattern (identifier) @local)])
(lambda_parameters [
  (identifier) @local
  (default_parameter name: (identifier) @local)
  (list_splat_pattern (identifier) @local)
  (dictionary_splat_pattern (identifier) @local)
])
(function_definition body: (_ (for_statement left: (identifier) @local)))
(as_pattern_target (identifier) @local)
(for_in_clause left: [
  (identifier) @local
  (pattern_list (identifier) @local)
  (tuple_pattern (identifier) @local)
])

(call function: (identifier) @call)
(call function: (attribute attribute: (identifier) @call.member))
(decorator [(identifier) @call (attribute attribute: (identifier) @call.member)])
(keyword_argument name: (identifier) @other.member)
(attribute attribute: (identifier) @other.member)
(type (identifier) @type)
(type (generic_type (identifier) @type))
(identifier) @other
