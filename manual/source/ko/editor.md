# SQL 편집기
자동 완성, 검사, 편집 단축키. 연결된 데이터베이스의 테이블과 그 서버의 SQL 문법에 맞춰 동작합니다.

## 자동 완성
key: editor.complete

치는 동안 목록이 뜹니다. {=enter} 또는 {=tab} 키로 고르고, 화살표나 {=ctrl-n} {=ctrl-p} 키로 움직입니다.

![JOIN 뒤에 나오는 조인 목록](completion)

이름과 키워드 말고도 이런 것이 나옵니다.

- 외래 키로 만든 조인 전체
- 별칭과 점 뒤에 모든 컬럼
- `INSERT INTO customers` 뒤에 행 전체
- `USE` 뒤에 데이터베이스

## 문장 틀
menu: 코드 > 문장 틀

`sel`을 치고 목록에서 고르면 `SELECT * FROM`이 들어갑니다. {=tab} 키로 다음 빈칸으로 갑니다.

![문장 틀 목록](templates)

직접 만들려면 SQL을 선택하고 **코드** 메뉴에서 **문장 틀로 저장**을 고릅니다. 빈칸은 `${name}`으로 쓰고, 선택한 텍스트가 들어갈 자리는 `${selected}`로 씁니다.

이름 뒤에 붙여 쓰는 틀도 있습니다. `orders.from`은 `SELECT * FROM orders`가 되고, `total.between`은 조건이 됩니다.

| 어디 뒤에 | 문장 틀 |
| --- | --- |
| 테이블 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 컬럼 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## 검사와 고치기
key: editor.changes editor.next-problem

물결 밑줄이 문제입니다. 없는 이름, `= NULL`, `WHERE` 없는 `DELETE` 등 38가지를 찾습니다. {editor.changes} 키를 누르면 고치는 방법이 나오고, {editor.next-problem} 키를 누르면 다음 문제로 갑니다.

![틀린 이름과 바꿀 이름](editor-fixes)

{editor.changes} 키는 문제가 없는 곳에서도 씁니다. `*`를 모든 컬럼으로 바꾸고, 서브쿼리를 `WITH`로 옮기고, 이어진 `OR`를 `IN`으로 바꿉니다.

필요 없는 검사는 **설정** > **SQL 검사**에서 끕니다. 열린 탭의 문제는 **문제** 패널에 모두 나옵니다.

## 정보 보기와 이동
key: editor.describe editor.definition

이름에 마우스를 올리거나 {editor.describe} 키를 누르면 테이블의 컬럼, 컬럼의 타입, 함수의 인수가 보입니다. {editor.definition} 키는 정의한 곳으로 가고, {editor.data} 키는 테이블 데이터를 엽니다.

{editor.next-usage} 키는 같은 이름이 나오는 다음 자리로 갑니다. {editor.rename} 키는 문장 안의 별칭, 컬럼, 테이블 이름을 한꺼번에 바꿉니다. 데이터베이스는 바뀌지 않습니다.

## 정렬
menu: 코드 > SQL 정렬
key: editor.format

```sql
select id,total from orders where status='paid' and total>100
```

정렬하면 이렇게 됩니다.

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![설정의 SQL 정렬 방식](settings-format)

설정에 옵션이 19개 있고, 바꿀 때마다 예제가 함께 바뀝니다.

## 빠르게 편집하기

| | |
| --- | --- |
| {editor.duplicate} | 줄이나 선택한 부분 복제 |
| {editor.delete-line} | 줄 삭제 |
| {editor.move-line-up} {editor.move-line-down} | 줄 이동 |
| {editor.comment} | 주석으로 바꾸기, 다시 풀기 |
| {editor.next-occurrence} | 같은 단어를 하나 더 선택. 커서가 여러 개 생깁니다 |
| {editor.columns} | 세로로 블록 선택 |
| {editor.extend} {editor.shrink} | 단어, 조건, 절, 문장 순으로 선택 넓히기와 좁히기 |
| {editor.surround} | 선택한 부분을 `coalesce( )`나 `CASE` 등으로 감싸기 |
| {paste-earlier} | 전에 복사한 것 붙여 넣기 |

## 긴 스크립트

{editor.statements} 키는 스크립트의 모든 문장을 목록으로 보여 주고, {editor.next-statement} 키는 다음 문장으로 갑니다. 줄 옆 화살표를 누르면 접힙니다. `-- region`과 `-- endregion` 사이는 한 덩어리로 접힙니다.
