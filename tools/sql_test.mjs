// Проверка подсветки T-SQL и разметки опасных мест из assets/index.html.
// Запуск: node tools/sql_test.mjs
import { readFileSync } from 'node:fs';

const html = readFileSync(new URL('../assets/index.html', import.meta.url), 'utf8');
const a = html.indexOf('// ==== SQL: begin'), b = html.indexOf('// ==== SQL: end');
if (a < 0 || b < 0) throw new Error('нет меток SQL: begin / SQL: end');
const { sqlTokens, sqlAnalyze, sqlRender } = new Function(html.slice(a, b) + '\nreturn { sqlTokens, sqlAnalyze, sqlRender };')();

const run = (sql) => sqlAnalyze(sqlTokens(sql)).map((x) => `${x.level}: ${x.label}`);
let fail = 0;
function check(name, sql, want) {
  const got = run(sql);
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) { fail++; console.log(`✗ ${name}\n   ждали: ${JSON.stringify(want)}\n   вышло: ${JSON.stringify(got)}`); }
  else console.log(`✓ ${name}`);
}

check('select — не опасен', 'SELECT a, b FROM dbo.T WHERE x = 1', []);
check('delete с where', 'DELETE FROM dbo.T WHERE id = 1', ['red: DELETE · dbo.T']);
check('delete без where', 'delete dbo.T', ['red: DELETE · dbo.T · без WHERE — все строки!']);
check('delete из временной', 'DELETE FROM #tmp WHERE a = 1; DELETE @t', ['weak: DELETE · #tmp', 'weak: DELETE · @t']);
check('delete по псевдониму', 'DELETE t FROM dbo.Big t JOIN #k k ON k.id = t.id', ['red: DELETE · dbo.Big · без WHERE (ограничено JOIN)']);
check('update', 'UPDATE dbo.T SET a = 1 WHERE b = 2', ['orange: UPDATE · dbo.T']);
check('update без where', 'UPDATE dbo.T SET a = 1', ['red: UPDATE · dbo.T · без WHERE — все строки!']);
check('update temp по псевдониму', 'UPDATE t SET a = 1 FROM #x t WHERE t.b = 2', ['weak: UPDATE · #x']);
check('update с case/else', "UPDATE dbo.T SET a = CASE WHEN b = 1 THEN 'x' ELSE 'y' END WHERE c = 1 SELECT 1",
  ['orange: UPDATE · dbo.T']);
check('insert select union', 'INSERT INTO dbo.T (a) SELECT 1 UNION ALL SELECT 2', ['orange: INSERT · dbo.T']);
check('insert values и следующий select отдельно', 'INSERT dbo.T VALUES (1) SELECT * FROM dbo.T', ['orange: INSERT · dbo.T']);
check('insert в temp', 'insert into #r exec dbo.p', ['weak: INSERT · #r']);
check('select into', 'SELECT * INTO dbo.Copy FROM dbo.T; SELECT * INTO #c FROM dbo.T',
  ['orange: SELECT INTO · dbo.Copy · создаёт таблицу', 'weak: SELECT INTO · #c']);
check('truncate / drop', 'TRUNCATE TABLE dbo.T\nGO\nDROP TABLE IF EXISTS #a, #b\nDROP TABLE dbo.X',
  ['red: TRUNCATE · dbo.T', 'weak: DROP TABLE · #a, #b', 'red: DROP TABLE · dbo.X']);
check('tempdb..#t', 'drop table tempdb..#t', ['weak: DROP TABLE · tempdb..#t']);
check('merge', 'MERGE dbo.T AS t USING #s s ON t.id = s.id WHEN MATCHED THEN UPDATE SET a = s.a WHEN NOT MATCHED THEN INSERT (a) VALUES (s.a);',
  ['orange: MERGE · dbo.T']);
check('merge с удалением', 'MERGE INTO dbo.T t USING s ON 1=1 WHEN NOT MATCHED BY SOURCE THEN DELETE;', ['red: MERGE · dbo.T · с удалением']);
check('cte + delete', ';WITH d AS (SELECT *, rn = ROW_NUMBER() OVER (ORDER BY id) FROM dbo.T) DELETE FROM d WHERE rn > 1',
  ['red: DELETE · d']);
check('заголовок процедуры и тело', 'ALTER PROCEDURE dbo.p @a int = 1 WITH EXECUTE AS OWNER AS\nBEGIN\n SET NOCOUNT ON;\n DELETE FROM dbo.T WHERE a = @a\nEND',
  ['yellow: ALTER PROCEDURE · dbo.p', 'red: DELETE · dbo.T']);
check('триггер: INSERT, UPDATE в заголовке не опасны', 'CREATE TRIGGER tr ON dbo.T AFTER INSERT, UPDATE AS IF UPDATE(a) PRINT 1',
  ['yellow: CREATE TRIGGER · tr']);
check('alter table drop column', 'ALTER TABLE dbo.T DROP COLUMN c', ['red: ALTER TABLE · dbo.T · DROP COLUMN']);
check('alter table add', 'ALTER TABLE dbo.T ADD c int NULL', ['yellow: ALTER TABLE · dbo.T']);
check('create table temp / index', 'CREATE TABLE #t (a int); CREATE INDEX ix ON #t (a); CREATE TABLE dbo.N (a int)',
  ['weak: CREATE TABLE · #t', 'weak: CREATE INDEX · ix', 'yellow: CREATE TABLE · dbo.N']);
check('FK ON DELETE CASCADE — не DELETE', 'ALTER TABLE dbo.C ADD CONSTRAINT fk FOREIGN KEY (p) REFERENCES dbo.P (id) ON DELETE CASCADE',
  ['yellow: ALTER TABLE · dbo.C']);
check('exec: обычная процедура не опасна, динамика — да', "EXEC dbo.p 1; EXEC (@sql); EXEC sp_executesql @s; EXEC master..xp_cmdshell 'dir'",
  ['yellow: EXEC · динамический SQL', 'yellow: EXEC · sp_executesql · динамический SQL', 'yellow: EXEC · master..xp_cmdshell · команда ОС']);
check('grant', 'GRANT SELECT, DELETE ON dbo.T TO u', ['yellow: GRANT · права доступа']);
check('курсор FOR UPDATE', 'DECLARE c CURSOR FOR SELECT a FROM dbo.T FOR UPDATE OF a', []);
check('строки и комментарии', "SELECT 'DELETE FROM x' -- DROP TABLE y\n/* UPDATE z /* вложенный */ SET a=1 */ FROM dbo.T", []);
check('offset fetch', 'SELECT a FROM dbo.T ORDER BY a OFFSET 5 ROWS FETCH NEXT 5 ROWS ONLY', []);
check('колонка close через запятую', 'UPDATE dbo.Q SET open = 1, close = 2 WHERE d = 1', ['orange: UPDATE · dbo.Q']);
check('if exists + delete без ;', 'IF EXISTS (SELECT 1 FROM dbo.T) DELETE dbo.T WHERE a = 1 ELSE PRINT 1', ['red: DELETE · dbo.T']);
check('кириллица в именах', 'DELETE FROM stg.[Справочник_Контрагенты] WHERE ПометкаУдаления = 0x01', ['red: DELETE · stg.[Справочник_Контрагенты]']);
check('delete from alias from real', 'DELETE FROM t FROM dbo.Big t WHERE t.id = 1; DELETE FROM x FROM #tmp x WHERE x.id = 1',
  ['red: DELETE · dbo.Big', 'weak: DELETE · #tmp']);
check('use и транзакции', 'USE [ProdDB]\nGO\nBEGIN TRAN t1\nDELETE FROM dbo.T WHERE id = 1\nIF @@ERROR <> 0 ROLLBACK TRAN t1 ELSE COMMIT',
  ['info: USE · [ProdDB] · смена БД', 'info: BEGIN TRAN · t1 · транзакция', 'red: DELETE · dbo.T', 'info: ROLLBACK · t1 · откат', 'info: COMMIT · фиксация']);
check('with rollback не дублируется', 'ALTER DATABASE App SET SINGLE_USER WITH ROLLBACK IMMEDIATE',
  ['yellow: ALTER DATABASE · App']);
check('незакрытая скобка сбрасывается на GO', 'SELECT (1 + 2\nGO\nDELETE FROM dbo.T WHERE id = 1',
  ['red: DELETE · dbo.T']);
check('begin try / begin..end не путаются с tran', 'BEGIN TRY BEGIN SELECT 1 END END TRY BEGIN CATCH ROLLBACK END CATCH',
  ['info: ROLLBACK · откат']);

// отрисовка: номера строк, классы, подпись блока
const r = sqlRender('SELECT 1\nDELETE FROM dbo.T\n  WHERE a = 1\n');
const lines = r.html.split('</span>\n').length;
const okRender = r.blocks.length === 1 && r.blocks[0].line === 1 && r.blocks[0].lastLine === 2
  && r.html.includes('dz dz-red dzs" data-n="2"') && r.html.includes('class="ln dz dz-red" data-n="3"')
  && r.html.includes('tg tg-red') && r.html.includes('data-lbl="DELETE · dbo.T"') && !r.html.includes('data-n="4"');
if (!okRender) { fail++; console.log('✗ отрисовка\n', r.html, r.blocks); } else console.log('✓ отрисовка');

console.log(fail ? `\nОшибок: ${fail}` : '\nВсё прошло');
process.exit(fail ? 1 : 0);
