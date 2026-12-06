use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use http::StatusCode;
use std::collections::HashMap;
use super::{
    APIError, APIErrorCode, ERR_ACCOUNT_NOT_ELIGIBLE, ERR_ADD_USER_INVALID_ARGUMENT,
    ERR_ADMIN_ACCOUNT_NOT_ELIGIBLE, ERR_ADMIN_RESOURCE_INVALID_ARGUMENT,
    ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND, ERR_CAST_FAILED, ERR_EVALUATOR_BINDING_DOES_NOT_EXIST,
    ERR_EVALUATOR_INVALID_ARGUMENTS, ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN,
    ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL,
    ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL_FOR_PARSING,
    ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_TOKEN,
    ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_DUPLICATE_FIELDS,
    ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_HOUR_CLOCK_AM_PM_MISMATCH,
    ERR_EVALUATOR_UNTERMINATED_TIMESTAMP_FORMAT_PATTERN_TOKEN,
    ERR_INCORRECT_SQL_FUNCTION_ARGUMENT_TYPE, ERR_INTEGER_OVERFLOW, ERR_INVALID_CAST,
    ERR_INVALID_CHECKSUM, ERR_INVALID_COLUMN_INDEX, ERR_INVALID_DECOMPRESSED_SIZE,
    ERR_LIKE_INVALID_INPUTS, ERR_MISSING_HEADERS, ERR_PARSE_ASTERISK_IS_NOT_ALONE_IN_SELECT_LIST,
    ERR_PARSE_CANNOT_MIX_SQB_AND_WILDCARD_IN_SELECT_LIST, ERR_PARSE_CAST_ARITY,
    ERR_PARSE_EMPTY_SELECT, ERR_PARSE_EXPECTED_ARGUMENT_DELIMITER, ERR_PARSE_EXPECTED_IDENT_FOR_ALIAS,
    ERR_PARSE_EXPECTED_IDENT_FOR_AT, ERR_PARSE_EXPECTED_IDENT_FOR_GROUP_NAME,
    ERR_PARSE_EXPECTED_LEFT_PAREN_BUILTIN_FUNCTION_CALL,
    ERR_PARSE_EXPECTED_LEFT_PAREN_VALUE_CONSTRUCTOR,
    ERR_PARSE_INVALID_CONTEXT_FOR_WILDCARD_IN_SELECT_LIST, ERR_PARSE_INVALID_TYPE_PARAM,
    ERR_PARSE_MALFORMED_JOIN, ERR_PARSE_NON_UNARY_AGGREGATE_FUNCTION_CALL,
    ERR_PARSE_SELECT_MISSING_FROM, ERR_PARSE_UNSUPPORTED_CALL_WITH_STAR,
    ERR_POST_POLICY_CONDITION_INVALID_FORMAT, ERR_VALUE_PARSE_FAILURE, http_status,
};

pub(super) fn insert_from_parse_expected_left_paren_value_constructor(errors: &mut HashMap<APIErrorCode, APIError>) {
    errors.insert(ERR_PARSE_EXPECTED_LEFT_PAREN_VALUE_CONSTRUCTOR, APIError {
        code: "ParseExpectedLeftParenValueConstructor".to_string(),
        description: "Did not find expected the left parenthesis in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_LEFT_PAREN_BUILTIN_FUNCTION_CALL, APIError {
        code: "ParseExpectedLeftParenBuiltinFunctionCall".to_string(),
        description: "Did not find the expected left parenthesis in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_ARGUMENT_DELIMITER, APIError {
        code: "ParseExpectedArgumentDelimiter".to_string(),
        description: "Did not find the expected argument delimiter in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_CAST_ARITY, APIError {
        code: "ParseCastArity".to_string(),
        description: "The SQL expression CAST has incorrect arity.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_INVALID_TYPE_PARAM, APIError {
        code: "ParseInvalidTypeParam".to_string(),
        description: "The SQL expression contains an invalid parameter value.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EMPTY_SELECT, APIError {
        code: "ParseEmptySelect".to_string(),
        description: "The SQL expression contains an empty SELECT.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_SELECT_MISSING_FROM, APIError {
        code: "ParseSelectMissingFrom".to_string(),
        description: "GROUP is not supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_IDENT_FOR_GROUP_NAME, APIError {
        code: "ParseExpectedIdentForGroupName".to_string(),
        description: "GROUP is not supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_IDENT_FOR_ALIAS, APIError {
        code: "ParseExpectedIdentForAlias".to_string(),
        description: "Did not find the expected identifier for the alias in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_UNSUPPORTED_CALL_WITH_STAR, APIError {
        code: "ParseUnsupportedCallWithStar".to_string(),
        description: "Only COUNT with (*) as a parameter is supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_NON_UNARY_AGGREGATE_FUNCTION_CALL, APIError {
        code: "ParseNonUnaryAggregateFunctionCall".to_string(),
        description: "Only one argument is supported for aggregate functions in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_MALFORMED_JOIN, APIError {
        code: "ParseMalformedJoin".to_string(),
        description: "JOIN is not supported in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_EXPECTED_IDENT_FOR_AT, APIError {
        code: "ParseExpectedIdentForAt".to_string(),
        description: "Did not find the expected identifier for AT name in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_ASTERISK_IS_NOT_ALONE_IN_SELECT_LIST, APIError {
        code: "ParseAsteriskIsNotAloneInSelectList".to_string(),
        description: "Other expressions are not allowed in the SELECT list when '*' is used without dot notation in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_CANNOT_MIX_SQB_AND_WILDCARD_IN_SELECT_LIST, APIError {
        code: "ParseCannotMixSqbAndWildcardInSelectList".to_string(),
        description: "Cannot mix [] and * in the same expression in a SELECT list in SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_PARSE_INVALID_CONTEXT_FOR_WILDCARD_IN_SELECT_LIST, APIError {
        code: "ParseInvalidContextForWildcardInSelectList".to_string(),
        description: "Invalid use of * in SELECT list in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INCORRECT_SQL_FUNCTION_ARGUMENT_TYPE, APIError {
        code: "IncorrectSqlFunctionArgumentType".to_string(),
        description: "Incorrect type of arguments in function call in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_VALUE_PARSE_FAILURE, APIError {
        code: "ValueParseFailure".to_string(),
        description: "Time stamp parse failure in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_ARGUMENTS, APIError {
        code: "EvaluatorInvalidArguments".to_string(),
        description: "Incorrect number of arguments in the function call in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INTEGER_OVERFLOW, APIError {
        code: "IntegerOverflow".to_string(),
        description: "Int overflow or underflow in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_LIKE_INVALID_INPUTS, APIError {
        code: "LikeInvalidInputs".to_string(),
        description: "Invalid argument given to the LIKE clause in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_CAST_FAILED, APIError {
        code: "CastFailed".to_string(),
        description: "Attempt to convert from one data type to another using CAST failed in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_CAST, APIError {
        code: "InvalidCast".to_string(),
        description: "Attempt to convert from one data type to another using CAST failed in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN, APIError {
        code: "EvaluatorInvalidTimestampFormatPattern".to_string(),
        description: "Time stamp format pattern requires additional fields in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL_FOR_PARSING, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternSymbolForParsing".to_string(),
        description: "Time stamp format pattern contains a valid format symbol that cannot be applied to time stamp parsing in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_DUPLICATE_FIELDS, APIError {
        code: "EvaluatorTimestampFormatPatternDuplicateFields".to_string(),
        description: "Time stamp format pattern contains multiple format specifiers representing the time stamp field in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_TIMESTAMP_FORMAT_PATTERN_HOUR_CLOCK_AM_PM_MISMATCH, APIError {
        code: "EvaluatorUnterminatedTimestampFormatPatternToken".to_string(),
        description: "Time stamp format pattern contains unterminated token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_UNTERMINATED_TIMESTAMP_FORMAT_PATTERN_TOKEN, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternToken".to_string(),
        description: "Time stamp format pattern contains an invalid token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_TOKEN, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternToken".to_string(),
        description: "Time stamp format pattern contains an invalid token in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_INVALID_TIMESTAMP_FORMAT_PATTERN_SYMBOL, APIError {
        code: "EvaluatorInvalidTimestampFormatPatternSymbol".to_string(),
        description: "Time stamp format pattern contains an invalid symbol in the SQL expression.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_EVALUATOR_BINDING_DOES_NOT_EXIST, APIError {
        code: "ErrEvaluatorBindingDoesNotExist".to_string(),
        description: "A column name or a path provided does not exist in the SQL expression".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_MISSING_HEADERS, APIError {
        code: "MissingHeaders".to_string(),
        description: "Some headers in the query are missing from the file. Check the file and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_COLUMN_INDEX, APIError {
        code: "InvalidColumnIndex".to_string(),
        description: "The column index is invalid. Please check the service documentation and try again.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_DECOMPRESSED_SIZE, APIError {
        code: error_code("InvalidDecompressedSize"),
        description: "The data provided is unfit for decompression".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADD_USER_INVALID_ARGUMENT, APIError {
        code: error_code("InvalidIAMCredentials"),
        description: "Credential is not allowed to be same as admin access key".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_RESOURCE_INVALID_ARGUMENT, APIError {
        code: error_code("InvalidResource"),
        description: "Policy, user or group names are not allowed to begin or end with space characters".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_ACCOUNT_NOT_ELIGIBLE, APIError {
        code: error_code("InvalidIAMCredentials"),
        description: "The administrator key is not eligible for this operation".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_ACCOUNT_NOT_ELIGIBLE, APIError {
        code: error_code("InvalidIAMCredentials"),
        description: "The account key is not eligible for this operation".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_ADMIN_SERVICE_ACCOUNT_NOT_FOUND, APIError {
        code: error_code("InvalidIAMCredentials"),
        description: "The specified service account is not found".to_string(),
        http_status_code: http_status(StatusCode::NOT_FOUND),
        ..Default::default()
    });
    errors.insert(ERR_POST_POLICY_CONDITION_INVALID_FORMAT, APIError {
        code: "PostPolicyInvalidKeyName".to_string(),
        description: "Invalid according to Policy: Policy Condition failed".to_string(),
        http_status_code: http_status(StatusCode::FORBIDDEN),
        ..Default::default()
    });
    errors.insert(ERR_INVALID_CHECKSUM, APIError {
        code: "InvalidArgument".to_string(),
        description: "Invalid checksum provided.".to_string(),
        http_status_code: http_status(StatusCode::BAD_REQUEST),
        ..Default::default()
    });
}
