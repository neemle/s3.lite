use crate::internal::s3select::sql::timestamp_text::{Time, format_sql_timestamp, parse_sql_timestamp};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::s3select::sql::value_contrib::timestamp_compare;
use crate::internal::s3select::sql::errors::err_invalid_data_type;
use crate::internal::s3select::sql::evaluate::FLOAT_CMP_TOLERANCE;
use crate::internal::s3select::sql::value::err_float::{err_arith_invalid_operator, err_arith_mismatched_types, err_cmp_invalid_bool_operator, infer_type_for_arith_op, infer_types_for_cmp};
use crate::internal::s3select::sql::value::infer_compare::{array_compare, bool_compare, float_arith_op, float_compare, int_arith_op, int_compare, string_compare};
use crate::internal::s3select::sql::value::value_data::ValueData;
use crate::internal::s3select::sql::value::value::Value;
use crate::internal::s3select::sql::value::cmp_op::CmpOp;
use crate::internal::s3select::sql::value::compare_operator::CompareOperator;
use crate::internal::s3select::sql::value::arith_op::ArithOp;

impl Value {
// When numeric types are compared, type promotions could happen. If
    // values do not have types (e.g. when reading from CSV), for
    // comparison operations, automatic type conversion happens by trying
    // to check if the value is a number (first an integer, then a float),
    // and falling back to string.
    pub(crate) fn compare_op(&mut self, op: CompareOperator, other: &mut Value) -> Result<bool> {
        match op {
            CompareOperator::Cmp(op) => self.compare_cmp(op, other),
            CompareOperator::Is => self.compare_is(false, other),
            CompareOperator::IsNot => self.compare_is(true, other),
            CompareOperator::NotEqualAngle => Err(err_arith_invalid_operator()),
        }
    }

// compareIs handles IS / IS NOT against null and missing; IS forwards to Equal, IS NOT to not equal otherwise.
    pub(super) fn compare_is(&mut self, is_not: bool, other: &mut Value) -> Result<bool> {
        if other.is_null() {
            // Missing is null
            return Ok((self.is_null() || self.is_missing()) != is_not);
        }
        if other.is_missing() {
            return Ok(self.is_missing() != is_not);
        }
        self.compare_cmp(if is_not { CmpOp::Ineq } else { CmpOp::Eq }, other)
    }

// compareCmp compares after the type conversion/inference that is needed if one of the Values is a byte-slice.
    pub(crate) fn compare_cmp(&mut self, op: CmpOp, other: &mut Value) -> Result<bool> {
        infer_types_for_cmp(self, other)?;
        self.compare_typed(op, other)
    }

// compareTyped compares two values whose types have been inferred.
    pub(super) fn compare_typed(&self, op: CmpOp, other: &Value) -> Result<bool> {
        // Check if either is nil
        if self.is_null() || other.is_null() {
            // If one is, both must be.
            return bool_compare(op, self.is_null(), other.is_null());
        }

        if other.is_missing() || self.is_missing() {
            // If one is, both must be.
            return bool_compare(op, self.is_missing(), other.is_missing());
        }

        // Check array values
        if let (ValueData::Array(a_arr), ValueData::Array(v_arr)) = (&other.value, &self.value) {
            return array_compare(op, a_arr, v_arr);
        }

        if self.is_numeric() && other.is_numeric() {
            return Ok(self.compare_numeric(op, other));
        }

        if let (ValueData::String(str_v), ValueData::String(str_a)) = (&self.value, &other.value) {
            return Ok(string_compare(op, str_v, str_a));
        }

        if let (ValueData::Bool(bool_v), ValueData::Bool(bool_a)) = (&self.value, &other.value) {
            return bool_compare(op, *bool_v, *bool_a);
        }

        if let (ValueData::Time(timestamp_v), ValueData::Time(timestamp_a)) = (&self.value, &other.value) {
            return Ok(timestamp_compare(op, *timestamp_v, *timestamp_a));
        }

        // Types cannot be compared, they do not match.
        match op {
            CmpOp::Eq => Ok(false),
            CmpOp::Ineq => Ok(true),
            _ => Err(err_cmp_invalid_bool_operator()),
        }
    }

pub(super) fn compare_numeric(&self, op: CmpOp, other: &Value) -> bool {
        if let (ValueData::Int64(int_v), ValueData::Int64(int_a)) = (&self.value, &other.value) {
            return int_compare(op, *int_v, *int_a);
        }

        // If both values are numeric, then at least one is
        // float since we got here, so we convert.
        float_compare(op, self.to_float().unwrap_or(0.0), other.to_float().unwrap_or(0.0))
    }
}

impl Value {
// For arithmetic operations, if both values are numeric then the
    // operation shall succeed. If the types are unknown automatic type
    // conversion to a number is attempted.
    pub(crate) fn arith_op(&mut self, op: ArithOp, other: &mut Value) -> Result<()> {
        infer_type_for_arith_op(self)?;

        infer_type_for_arith_op(other)?;

        if !self.is_numeric() || !other.is_numeric() {
            return Err(err_invalid_data_type(err_arith_mismatched_types()).into());
        }

        if let (ValueData::Int64(int_v), ValueData::Int64(int_a)) = (&self.value, &other.value) {
            let res = int_arith_op(op, *int_v, *int_a)?;
            self.set_int(res);
        } else {
            // Convert arguments to float
            let res = float_arith_op(op, self.to_float().unwrap_or(0.0), other.to_float().unwrap_or(0.0))?;
            self.set_float(res);
        }
        Ok(())
    }
}

// All the bytesTo* functions defined below assume the value is a byte-slice.

impl Value {
// Converts untyped value into int. None only if there is a conversion failure.
    pub(crate) fn bytes_to_int(&self) -> Option<i64> {
        self.bytes_to_string().trim().parse::<i64>().ok()
    }

// Converts untyped value into float. None only if there is a conversion failure.
    pub(crate) fn bytes_to_float(&self) -> Option<f64> {
        self.bytes_to_string().trim().parse::<f64>().ok()
    }

// Converts untyped value into bool. None only if there is a conversion failure.
    pub(crate) fn bytes_to_bool(&self) -> Option<bool> {
        match self.bytes_to_string().trim().to_lowercase().as_str() {
            "t" | "true" | "1" => Some(true),
            "f" | "false" | "0" => Some(false),
            _ => None,
        }
    }

// bytesToString - never fails, but returns empty string if value is not bytes.
    pub(crate) fn bytes_to_string(&self) -> String {
        match &self.value {
            ValueData::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            _ => String::new(),
        }
    }

// Calculates minimum or maximum of v and a and assigns the result to
    // v - it works only on numeric arguments, where `v` is already
    // assumed to be numeric and `a` is numeric (the aggregation converted
    // it).
    pub(crate) fn minmax(&mut self, other: &Value, is_max: bool, is_first_row: bool) {
        // In case of first row, set v to a.
        if is_first_row {
            match &other.value {
                ValueData::Int64(int_a) => self.set_int(*int_a),
                _ => self.set_float(other.to_float().unwrap_or(0.0)),
            }
            return;
        }

        if let (ValueData::Int64(int_v), ValueData::Int64(int_a)) = (&self.value, &other.value) {
            self.set_int(if is_max { *int_v.max(int_a) } else { *int_v.min(int_a) });
            return;
        }

        let float_v = self.to_float().unwrap_or(0.0);
        let float_a = other.to_float().unwrap_or(0.0);
        self.set_float(if is_max { float_v.max(float_a) } else { float_v.min(float_a) });
    }
}
