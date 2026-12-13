(comment) @comment
(operation_type) @keyword
["fragment" "on"] @keyword
(operation_definition (name) @title)
(fragment_name) @title
(named_type) @type
(variable) @variable.special

(field (name) @function)
(field (name) @constructor (selection_set))
(alias (name) @string.special.symbol)
(argument (name) @attribute)
(object_field (name) @property)
(directive "@" @constant (name) @constant)

(string_value) @string
[(int_value) (float_value)] @number
(boolean_value) @boolean
[(null_value) (enum_value)] @constant

["{" "}" "(" ")" "[" "]"] @punctuation.bracket
[":" (comma)] @punctuation.delimiter
["!" "=" "..."] @operator
