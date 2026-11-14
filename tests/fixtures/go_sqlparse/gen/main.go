// Go reference for the DOS-83 S3 Select SQL parser differential test (tests/s3select_sql_diff.rs).
//
// Runs the REAL internal/s3select/sql.ParseSelectStatement (participle v0.7.1 grammar + analysis) over a fixed corpus:
// hand written queries (valid and malformed) plus deterministic token-level mutations of the valid ones (delete / swap /
// duplicate / truncate / splice a vocabulary token). Prints {q, ok, code, msg} per query as JSON. The Rust port must give
// the same verdict and the same error text. Regenerate with scripts/gen_go_sqlparse.sh (Docker + silo-gomod volume).
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"regexp"
	"strings"

	"github.com/minio/minio/internal/s3select/sql"
)

type result struct {
	Q    string `json:"q"`
	OK   bool   `json:"ok"`
	Code string `json:"code,omitempty"`
	Msg  string `json:"msg,omitempty"`
}

type coder interface {
	ErrorCode() string
	ErrorMessage() string
}

var bases = []string{
	"SELECT * FROM S3Object",
	"select * from s3object s where s.a > 1",
	"SELECT s.a, s.b AS bb FROM S3Object s WHERE s.a = 'x' AND s.b <> 2 OR NOT s.c",
	"SELECT COUNT(*) FROM S3Object",
	"SELECT COUNT(s.a), SUM(s.b), AVG(s.c), MIN(s.d), MAX(s.e) FROM S3Object s",
	"SELECT CAST(s.a AS INT), CAST('1' AS FLOAT) FROM S3Object s",
	"SELECT SUBSTRING(s.a FROM 2 FOR 3), SUBSTRING(s.a, 1, 2) FROM S3Object s",
	"SELECT TRIM(BOTH ' ' FROM s.a), TRIM(s.b), LOWER(s.c), UPPER(s.d) FROM S3Object s",
	"SELECT EXTRACT(YEAR FROM s.t), DATE_ADD(DAY, 1, s.t), DATE_DIFF(HOUR, s.t, UTCNOW()) FROM S3Object s",
	"SELECT s.a FROM S3Object s WHERE s.a IS NOT NULL AND s.b IS NULL",
	"SELECT s.a FROM S3Object s WHERE s.a BETWEEN 1 AND 5 AND s.b NOT BETWEEN 2 AND 3",
	"SELECT s.a FROM S3Object s WHERE s.a LIKE 'a%' ESCAPE '\\' OR s.b NOT LIKE '%b'",
	"SELECT s.a FROM S3Object s WHERE s.a IN (1, 2, 3) AND s.b IN s.list[*]",
	"SELECT s.a[0], s.b['k'], s.c.d.e, s.f[*].g, s.h.* FROM S3Object s",
	"SELECT * FROM S3Object[*].a.b s LIMIT 10",
	"SELECT s.\"A b\" FROM S3Object s WHERE s.x = -1.5e3 + 2 * 3 / 4 % 5",
	"SELECT COALESCE(s.a, 'z'), NULLIF(s.b, 1), CHAR_LENGTH(s.c), TO_STRING(s.d), TO_TIMESTAMP(s.e) FROM S3Object s",
	"SELECT s.a FROM S3Object s WHERE (s.a = 1 OR s.b = 2) AND (s.c)",
	"SELECT s.a FROM S3Object s WHERE s.a = TRUE AND s.b = FALSE AND s.c = NULL AND s.d = MISSING",
	"SELECT s._1, s._2 FROM S3Object AS s WHERE CAST(s._1 AS DECIMAL) > 2",
	"SELECT 1, 2.5, 'a''b', \"q\"\"q\" FROM S3Object",
	"SELECT s.a FROM S3Object s LIMIT 5",
	"select a from s3object where a = 1",
	"SELECT * FROM S3Object s WHERE s.a LIKE s.b",
	"SELECT * FROM S3Object s WHERE s.a = [1, 2]",
	"SELECT EXTRACT(TIMEZONE_HOUR FROM s.t) FROM S3Object s",
	"SELECT COUNT(1) FROM S3Object",
}

var hand = []string{
	"", " ", ";", "select", "select *", "select * from", "select * from s3object;", "select * from s3object ;",
	"select 'abc from s3object", "select * from s3object where", "select * from s3object limit", "select * from s3object limit x",
	"select * from s3object limit -1", "select * from s3object limit 1.5", "select * from s3object limit 99999999999999999999",
	"select a[99999999999999999999] from s3object", "select a[010] from s3object", "select a[09] from s3object",
	"select 99999999999999999999999999999 from s3object", "select " + strings.Repeat("9", 400) + ".5 from s3object",
	"select a from s3object order by a", "select a from s3object group by a", "select * from s3object, s3object",
	"select (a from s3object", "select a) from s3object", "select a,, b from s3object", "select from s3object",
	"select * s3object", "selec * from s3object", "select count() from s3object", "select count(*, a) from s3object",
	"select count(a, b) from s3object", "select cast(a as foo) from s3object", "select a int from s3object",
	"select é from s3object", "select aé from s3object", "select a from s3objecté", "select #a from s3object",
	"select a from s3object where a = 'x' and", "select a from s3object where not", "select a from s3object where a is",
	"select a from s3object where a is not", "select a from s3object where a not", "select a from s3object where a in",
	"select a from s3object where a in ()", "select a from s3object where a in (1,)", "select a from s3object where a between 1",
	"select a from s3object where a between 1 and", "select a from s3object where a like", "select a from s3object where a like 'x' escape",
	"select substring(a from) from s3object", "select substring(a for 1) from s3object", "select trim(both from a) from s3object",
	"select trim(leading 'x' a) from s3object", "select extract(year a) from s3object", "select extract(week from a) from s3object",
	"select date_add(year, 1) from s3object", "select date_diff(week, a, b) from s3object", "select a as from s3object",
	"select a as 'x y' from s3object", "select a as \"x\" from s3object", "select a b from s3object", "select a.b.c from s3object a",
	"select * from s3object a b", "select * from s3object[1]", "select * from s3object.a", "select * from s3object.*",
	"select * from s3object[*]", "select * from s3object['a']", "select * from s3object foo.bar", "select * from other",
	"select * from s3object where a = 1 limit 1 limit 2", "select * from s3object where a == 1", "select * from s3object where a !== 1",
	"select * from s3object where a = = 1", "select 1 from s3object where a <", "select -a from s3object", "select --a from s3object",
	"select a + from s3object", "select + a from s3object", "select a * * b from s3object", "select a % from s3object",
	"select count(*) + 1 from s3object", "select count(*), a from s3object", "select sum(count(a)) from s3object",
	"select avg(a) from s3object where sum(a) > 1", "select max(*) from s3object", "select a from s3object where a.b[*] = 1",
	"select \"a from s3object", "select a from s3object where a = 'it''s'", "select a from s3object where a = 'it''s",
	"SELECT\t*\nFROM\r\nS3Object", "select\n*\nfrom\ns3object\nwhere\n", "select * from s3object where\n\na ==", "select ?", "select $1 from s3object",
	"select a from s3object where a = :x", "select a from s3object where a = @x", "select `a` from s3object", "select [1] from s3object",
	"select [1, 2] from s3object", "select (1, 2) from s3object", "select ((1)) from s3object", "select (()) from s3object",
	"select a from s3object where (a", "select a from s3object where [a", "select s.* from s3object s", "select s.*, 1 from s3object s",
	"select x.* from s3object s", "select count(*) from s3object s where s.a = 1 and s.b", "select upper() from s3object",
	"select utcnow(1) from s3object", "select to_string() from s3object", "select coalesce() from s3object",
	"select cast() from s3object", "select cast(a) from s3object", "select cast(a as) from s3object", "select cast(a as int from s3object",
}

var vocab = []string{
	"SELECT", "FROM", "WHERE", "LIMIT", "AND", "OR", "NOT", "IS", "NULL", "IN", "LIKE", "ESCAPE", "BETWEEN", "AS", "COUNT", "CAST",
	"(", ")", "[", "]", ",", ".", "*", "+", "-", "/", "%", "=", "<>", "!=", "<=", "<", ">", ">=", "'x'", "\"q\"", "1", "2.5", "x", "s3object",
	"[*]", ".*", "YEAR", "FROM", "TRUE", "MISSING", "INT", "SUBSTRING", "TRIM", "BOTH", "FOR", "EXTRACT", "DATE_ADD", "LOWER",
}

var tokRe = regexp.MustCompile(`'(?:[^']|'')*'|"(?:[^"]|"")*"|\[\*\]|\.\*|<>|!=|<=|>=|[A-Za-z_][A-Za-z0-9_]*|\d*\.\d+|\d+|[-+*/%,.()=<>\[\]]`)

func run(q string) result {
	_, err := sql.ParseSelectStatement(q)
	if err == nil {
		return result{Q: q, OK: true}
	}
	if c, ok := err.(coder); ok {
		return result{Q: q, Code: c.ErrorCode(), Msg: c.ErrorMessage()}
	}
	return result{Q: q, Code: "?", Msg: err.Error()}
}

func mutations(q string) []string {
	toks := tokRe.FindAllString(q, -1)
	join := func(t []string) string { return strings.Join(t, " ") }
	var out []string
	for i := range toks {
		del := append(append([]string{}, toks[:i]...), toks[i+1:]...)
		out = append(out, join(del))
		out = append(out, join(toks[:i]))
		dup := append(append(append([]string{}, toks[:i+1]...), toks[i]), toks[i+1:]...)
		out = append(out, join(dup))
		v := vocab[(i*7+len(q))%len(vocab)]
		rep := append([]string{}, toks...)
		rep[i] = v
		out = append(out, join(rep))
		v2 := vocab[(i*13+len(q)*3+5)%len(vocab)]
		ins := append(append(append([]string{}, toks[:i]...), v2), toks[i:]...)
		out = append(out, join(ins))
	}
	return out
}

func main() {
	seen := map[string]bool{}
	var res []result
	add := func(q string) {
		if seen[q] {
			return
		}
		seen[q] = true
		res = append(res, run(q))
	}
	for _, q := range hand {
		add(q)
	}
	for _, q := range bases {
		add(q)
		for _, m := range mutations(q) {
			add(m)
		}
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(res); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
