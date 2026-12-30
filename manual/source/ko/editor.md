# SQL 편집기

## 자동 완성
key: editor.complete

SQL을 입력하면 자동 완성 목록이 나타납니다. 화살표 키나 {=ctrl-n} {=ctrl-p} 키로 항목을 이동하고 {=enter} 또는 {=tab} 키로 입력합니다.

![JOIN 뒤에 나타난 조인 목록](completion)

이름과 키워드 외에 다음 항목도 자동으로 완성됩니다.

- 외래 키를 기준으로 만든 조인 구문
- 별칭과 점 뒤에 입력할 모든 컬럼
- `INSERT INTO customers` 뒤에 입력할 행
- `USE` 뒤에 입력할 데이터베이스 이름

## 문장 틀
menu: 코드 > 문장 틀

문장 틀은 짧은 이름으로 입력하는 SQL 구문입니다. 예를 들어 `sel`을 입력하고 목록에서 선택하면 `SELECT * FROM`이 입력됩니다. {=tab} 키를 누르면 다음 빈칸으로 이동합니다.

![문장 틀 목록](templates)

문장 틀을 만들려면 SQL을 선택하고 **코드** 메뉴에서 **문장 틀로 저장**을 선택합니다. 빈칸은 `${name}` 형식으로 쓰고, 선택한 텍스트가 들어갈 위치는 `${selected}`로 씁니다.

이름 뒤에 점을 찍고 사용하는 문장 틀도 있습니다. `orders.from`은 `SELECT * FROM orders`로, `total.between`은 `total` 컬럼의 조건으로 바뀝니다.

| 위치 | 문장 틀 |
| --- | --- |
| 테이블 뒤 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 컬럼 뒤 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## SQL 검사와 수정
key: editor.changes editor.next-problem

존재하지 않는 이름, `= NULL`, `WHERE` 없는 `DELETE` 같은 문제에 물결 밑줄이 표시됩니다. 검사 항목은 모두 38개입니다. {editor.changes} 키를 누르면 수정 방법을 선택할 수 있고, {editor.next-problem} 키를 누르면 다음 문제로 이동합니다.

![잘못된 이름과 수정 제안](editor-fixes)

{editor.changes} 키로 `*`를 모든 컬럼으로 바꾸거나, 서브쿼리를 `WITH`로 옮기거나, 여러 `OR` 조건을 `IN`으로 합칠 수도 있습니다.

사용하지 않을 검사는 **설정** > **SQL 검사**에서 끕니다. 열린 탭의 문제는 **문제** 패널에 모두 표시됩니다.

## 정보 보기와 이동
key: editor.describe editor.definition

이름에 마우스를 올리거나 {editor.describe} 키를 누르면 테이블의 컬럼, 컬럼의 타입, 함수의 인수가 표시됩니다. 정의로 이동하려면 {editor.definition} 키를, 테이블 데이터를 열려면 {editor.data} 키를 누릅니다.

{editor.next-usage} 키를 누르면 같은 이름이 사용된 다음 위치로 이동합니다. {editor.rename} 키를 누르면 문장에 있는 별칭, 컬럼, 테이블의 이름을 한 번에 바꿀 수 있습니다. 데이터베이스에 있는 이름은 바뀌지 않습니다.

## SQL 정렬
menu: 코드 > SQL 정렬
key: editor.format

선택한 문장의 줄바꿈과 들여쓰기를 정리합니다. 선택한 문장이 없으면 전체 텍스트를 정렬합니다.

```sql
select id,total from orders where status='paid' and total>100
```

정렬한 결과는 다음과 같습니다.

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![설정의 SQL 정렬 방식 페이지](settings-format)

정렬 방식은 **설정** > **SQL 정렬 방식**에서 변경합니다. 옵션은 19개이며, 변경한 결과를 예제에서 확인할 수 있습니다.

## 편집 단축키

| | |
| --- | --- |
| {editor.duplicate} | 줄 또는 선택한 텍스트 복제 |
| {editor.delete-line} | 줄 삭제 |
| {editor.move-line-up} {editor.move-line-down} | 줄을 위나 아래로 이동 |
| {editor.comment} | 주석 처리 또는 해제 |
| {editor.next-occurrence} | 같은 단어를 다음 위치에서 추가로 선택 |
| {editor.columns} | 세로 블록 선택 |
| {editor.extend} {editor.shrink} | 선택 범위 확장과 축소 |
| {editor.surround} | 선택한 텍스트를 `coalesce( )`, `CASE` 등으로 감싸기 |
| {paste-earlier} | 이전에 복사한 내용 붙여넣기 |

## 긴 스크립트

{editor.statements} 키를 누르면 스크립트의 문장 목록이 표시되고, {editor.next-statement} 키를 누르면 다음 문장으로 이동합니다. 줄 옆의 화살표를 누르면 문장을 접을 수 있습니다. `-- region`과 `-- endregion` 사이의 줄은 한 번에 접힙니다.
