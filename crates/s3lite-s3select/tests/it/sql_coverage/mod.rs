//! The corners of the SQL subset that the other tables do not reach: aggregations inside of other expressions, the comparison
//! of every pair of types, the values the reference formats in its own way, LIKE with NUL characters, dates given as text and
//! the errors of every function. One table per object; a failing table lists all of its differing cases at once.

mod json_every;
mod columns_without;
mod constants;

