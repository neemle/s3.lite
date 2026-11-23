use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_INVALID_DATA_TYPE, ERR_INVALID_FILE_HEADER_INFO,
    ERR_INVALID_JSON_TYPE, ERR_INVALID_QUOTE_FIELDS, ERR_INVALID_REQUEST_PARAMETER,
    ERR_INVALID_TABLE_ALIAS, ERR_INVALID_TEXT_ENCODING, ERR_LEXER_INVALID_CHAR,
    ERR_LEXER_INVALID_ION_LITERAL, ERR_LEXER_INVALID_LITERAL, ERR_LEXER_INVALID_OPERATOR,
    ERR_MISSING_REQUIRED_PARAMETER, ERR_OBJECT_SERIALIZATION_CONFLICT,
    ERR_PARSE_EXPECTED2_TOKEN_TYPES, ERR_PARSE_EXPECTED_DATE_PART, ERR_PARSE_EXPECTED_EXPRESSION,
    ERR_PARSE_EXPECTED_KEYWORD, ERR_PARSE_EXPECTED_LEFT_PAREN_AFTER_CAST, ERR_PARSE_EXPECTED_MEMBER,
    ERR_PARSE_EXPECTED_NUMBER, ERR_PARSE_EXPECTED_RIGHT_PAREN_BUILTIN_FUNCTION_CALL,
    ERR_PARSE_EXPECTED_TOKEN_TYPE, ERR_PARSE_EXPECTED_TYPE_NAME, ERR_PARSE_EXPECTED_WHEN_CLAUSE,
    ERR_PARSE_MISSING_IDENT_AFTER_AT, ERR_PARSE_UNEXPECTED_KEYWORD, ERR_PARSE_UNEXPECTED_OPERATOR,
    ERR_PARSE_UNEXPECTED_TERM, ERR_PARSE_UNEXPECTED_TOKEN, ERR_PARSE_UNKNOWN_OPERATOR,
    ERR_PARSE_UNSUPPORTED_ALIAS, ERR_PARSE_UNSUPPORTED_CASE, ERR_PARSE_UNSUPPORTED_CASE_CLAUSE,
    ERR_PARSE_UNSUPPORTED_LITERALS_GROUP_BY, ERR_PARSE_UNSUPPORTED_SELECT,
    ERR_PARSE_UNSUPPORTED_SYNTAX, ERR_PARSE_UNSUPPORTED_TOKEN, ERR_UNSUPPORTED_RANGE_HEADER,
    ERR_UNSUPPORTED_SQL_OPERATION, ERR_UNSUPPORTED_SQL_STRUCTURE, ERR_UNSUPPORTED_SYNTAX, http_status,
};

pub(super) fn insert_from_invalid_file_header_info(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_INVALID_FILE_HEADER_INFO, APIError {
        code: "InvalidFileHeaderInfo".to_string(),
        description: "The FileHeaderInfo is invalid. Only NONE, USE, and IGNORE are supported.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_JSON_TYPE, APIError {
        code: "InvalidJsonType".to_string(),
        description: "The JsonType is invalid. Only DOCUMENT and LINES are supported at this time.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_QUOTE_FIELDS, APIError {
        code: "InvalidQuoteFields".to_string(),
        description: "The QuoteFields is invalid. Only ALWAYS and ASNEEDED are supported.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_REQUEST_PARAMETER, APIError {
        code: "InvalidRequestParameter".to_string(),
        description: "The value of a parameter in SelectRequest element is invalid. Check the service API documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_DATA_TYPE, APIError {
        code: "InvalidDataType".to_string(),
        description: "The SQL expression contains an invalid data type.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_TEXT_ENCODING, APIError {
        code: "InvalidTextEncoding".to_string(),
        description: "Invalid encoding type. Only UTF-8 encoding is supported at this time.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_TABLE_ALIAS, APIError {
        code: "InvalidTableAlias".to_string(),
        description: "The SQL expression contains an invalid table alias.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_REQUIRED_PARAMETER, APIError {
        code: "MissingRequiredParameter".to_string(),
        description: "The SelectRequest entity is missing a required parameter. Check the service documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_OBJECT_SERIALIZATION_CONFLICT, APIError {
        code: "ObjectSerializationConflict".to_string(),
        description: "The SelectRequest entity can only contain one of CSV or JSON. Check the service documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_SQL_OPERATION, APIError {
        code: "UnsupportedSqlOperation".to_string(),
        description: "Encountered an unsupported SQL operation.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_SQL_STRUCTURE, APIError {
        code: "UnsupportedSqlStructure".to_string(),
        description: "Encountered an unsupported SQL structure. Check the SQL Reference.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_SYNTAX, APIError {
        code: "UnsupportedSyntax".to_string(),
        description: "Encountered invalid syntax.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_UNSUPPORTED_RANGE_HEADER, APIError {
        code: "UnsupportedRangeHeader".to_string(),
        description: "Range header is not supported for this operation.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_CHAR, APIError {
        code: "LexerInvalidChar".to_string(),
        description: "The SQL expression contains an invalid character.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_OPERATOR, APIError {
        code: "LexerInvalidOperator".to_string(),
        description: "The SQL expression contains an invalid literal.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_LITERAL, APIError {
        code: "LexerInvalidLiteral".to_string(),
        description: "The SQL expression contains an invalid operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LEXER_INVALID_ION_LITERAL, APIError {
        code: "LexerInvalidIONLiteral".to_string(),
        description: "The SQL expression contains an invalid operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_DATE_PART, APIError {
        code: "ParseExpectedDatePart".to_string(),
        description: "Did not find the expected date part in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_KEYWORD, APIError {
        code: "ParseExpectedKeyword".to_string(),
        description: "Did not find the expected keyword in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_TOKEN_TYPE, APIError {
        code: "ParseExpectedTokenType".to_string(),
        description: "Did not find the expected token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED2_TOKEN_TYPES, APIError {
        code: "ParseExpected2TokenTypes".to_string(),
        description: "Did not find the expected token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_NUMBER, APIError {
        code: "ParseExpectedNumber".to_string(),
        description: "Did not find the expected number in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_RIGHT_PAREN_BUILTIN_FUNCTION_CALL, APIError {
        code: "ParseExpectedRightParenBuiltinFunctionCall".to_string(),
        description: "Did not find the expected right parenthesis character in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_TYPE_NAME, APIError {
        code: "ParseExpectedTypeName".to_string(),
        description: "Did not find the expected type name in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_WHEN_CLAUSE, APIError {
        code: "ParseExpectedWhenClause".to_string(),
        description: "Did not find the expected WHEN clause in the SQL expression. CASE is not supported.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_TOKEN, APIError {
        code: "ParseUnsupportedToken".to_string(),
        description: "The SQL expression contains an unsupported token.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_LITERALS_GROUP_BY, APIError {
        code: "ParseUnsupportedLiteralsGroupBy".to_string(),
        description: "The SQL expression contains an unsupported use of GROUP BY.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_MEMBER, APIError {
        code: "ParseExpectedMember".to_string(),
        description: "The SQL expression contains an unsupported use of MEMBER.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_SELECT, APIError {
        code: "ParseUnsupportedSelect".to_string(),
        description: "The SQL expression contains an unsupported use of SELECT.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_CASE, APIError {
        code: "ParseUnsupportedCase".to_string(),
        description: "The SQL expression contains an unsupported use of CASE.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_CASE_CLAUSE, APIError {
        code: "ParseUnsupportedCaseClause".to_string(),
        description: "The SQL expression contains an unsupported use of CASE.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_ALIAS, APIError {
        code: "ParseUnsupportedAlias".to_string(),
        description: "The SQL expression contains an unsupported use of ALIAS.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_SYNTAX, APIError {
        code: "ParseUnsupportedSyntax".to_string(),
        description: "The SQL expression contains unsupported syntax.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNKNOWN_OPERATOR, APIError {
        code: "ParseUnknownOperator".to_string(),
        description: "The SQL expression contains an invalid operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_MISSING_IDENT_AFTER_AT, APIError {
        code: "ParseMissingIdentAfterAt".to_string(),
        description: "Did not find the expected identifier after the @ symbol in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_OPERATOR, APIError {
        code: "ParseUnexpectedOperator".to_string(),
        description: "The SQL expression contains an unexpected operator.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_TERM, APIError {
        code: "ParseUnexpectedTerm".to_string(),
        description: "The SQL expression contains an unexpected term.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_TOKEN, APIError {
        code: "ParseUnexpectedToken".to_string(),
        description: "The SQL expression contains an unexpected token.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNEXPECTED_KEYWORD, APIError {
        code: "ParseUnexpectedKeyword".to_string(),
        description: "The SQL expression contains an unexpected keyword.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_EXPRESSION, APIError {
        code: "ParseExpectedExpression".to_string(),
        description: "Did not find the expected SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_LEFT_PAREN_AFTER_CAST, APIError {
        code: "ParseExpectedLeftParenAfterCast".to_string(),
        description: "Did not find expected the left parenthesis in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
}
