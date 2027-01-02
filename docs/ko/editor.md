# SQL 편집기

## 자동 완성
key: editor.complete

SQL을 입력하면 자동 완성 목록이 표시됩니다. 화살표 키나 {=ctrl-n} {=ctrl-p} 키로 항목을 선택하고 {=enter} 또는 {=tab} 키를 누르면 입력됩니다.

![JOIN 뒤에 나타난 조인 목록](completion)

테이블과 컬럼 이름, 키워드 외에 다음 항목도 자동으로 완성할 수 있습니다.

- 외래 키를 기준으로 한 조인 구문 전체
- 별칭과 점을 입력한 뒤: 모든 컬럼
- `INSERT INTO customers`를 입력한 뒤: 한 행의 값 전체
- `SELECT`나 `GROUP BY`를 입력한 뒤: 모든 컬럼을 한 번에
- `USE`를 입력한 뒤: 데이터베이스 이름
- `::`를 입력한 뒤와 새 컬럼: 타입

자동 완성은 **설정** > **SQL 편집기**에서 변경할 수 있습니다. 예를 들어 테이블 이름에 별칭을 추가하거나, 현재 스키마의 이름만 표시할 수 있습니다.

`EXECUTE`나 `PREPARE … FROM` 뒤에 오는 문자열처럼 문자열 안에 있는 SQL에도 색상 표시와 자동 완성이 적용됩니다. 다른 문자열에 적용하려면 앞에 `/* language=SQL */`을 입력합니다.

## SQL 템플릿
menu: 코드 > SQL 템플릿

SQL 템플릿을 사용하면 자주 사용하는 SQL을 짧은 이름으로 입력할 수 있습니다. 예를 들어 `sel`을 입력하고 목록에서 선택하면 `SELECT * FROM`이 입력됩니다. 채워야 할 빈칸이 있으면 {=tab} 키를 눌러 다음 빈칸으로 이동합니다.

![SQL 템플릿 목록](templates)

템플릿을 직접 만들 수도 있습니다.

1. 템플릿으로 만들 SQL을 선택합니다.
2. **코드** 메뉴에서 **SQL 템플릿으로 저장**을 선택합니다.
3. 값을 입력할 빈칸은 `${name}` 형식으로 작성합니다. `${selected}`에는 템플릿을 사용할 때 선택한 텍스트가 들어갑니다.

테이블이나 컬럼 이름 뒤에 점을 입력해 사용하는 템플릿도 있습니다. 예를 들어 `orders.from`은 `SELECT * FROM orders`로 바뀌고, `total.between`은 `total` 컬럼의 조건으로 바뀝니다.

| 위치 | 템플릿 |
| --- | --- |
| 테이블 이름 뒤 | `from` `cfrom` `afrom` `count` `where` `join` `insert` `update` `delete` |
| 컬럼 이름 뒤 | `cast` `coalesce` `isnull` `notnull` `in` `between` `count` |

## SQL 검사와 수정
key: editor.changes editor.next-problem

존재하지 않는 이름, `= NULL`, `WHERE`가 없는 `DELETE`처럼 문제가 있는 SQL에는 밑줄이 표시됩니다.

- 수정 방법을 보려면 {editor.changes} 키를 누릅니다.
- 다음 문제로 이동하려면 {editor.next-problem} 키를 누릅니다.

![잘못된 이름과 수정 제안](editor-fixes)

문제가 없는 SQL에서도 {editor.changes} 키로 다음과 같이 변경할 수 있습니다.

- `*`를 모든 컬럼 이름으로 바꾸기
- 서브쿼리를 `WITH`로 옮기기
- 여러 `OR` 조건을 `IN`으로 합치기

검사 항목은 **설정** > **SQL 검사**에서 하나씩 끌 수 있습니다. 열려 있는 탭의 문제는 **문제** 패널에 목록으로 표시됩니다.

## 정보 보기와 이동
key: editor.describe editor.definition

이름에 마우스를 올리면 테이블의 컬럼, 컬럼의 타입, 함수의 인수가 표시됩니다. 커서가 있는 이름에는 다음 단축키를 사용할 수 있습니다.

- {editor.describe}: 정보 보기
- {editor.arguments}: 함수의 인수 보기
- {editor.definition}: 정의로 이동
- {editor.data}: 테이블 데이터 열기
- {editor.next-usage}: 같은 이름이 사용된 다음 위치로 이동
- {editor.usages}: 모든 콘솔과 파일에서 이름 찾기
- {editor.rename}: 이름 바꾸기

이름 바꾸기는 SQL 문에 있는 별칭, 컬럼, 테이블 이름을 한 번에 변경합니다. 데이터베이스의 실제 이름은 변경되지 않습니다.

## SQL 서식
menu: 코드 > SQL 서식
key: editor.format

SQL의 줄바꿈과 들여쓰기를 일정한 형식으로 정리합니다. SQL 문을 선택한 경우 선택한 SQL 문만, 선택하지 않은 경우 전체 텍스트를 정리합니다.

```sql
select id,total from orders where status='paid' and total>100
```

위의 SQL은 다음과 같이 바뀝니다.

```sql
SELECT id, total
FROM orders
WHERE status = 'paid' AND total > 100
```

![설정의 SQL 서식 페이지](settings-format)

형식은 **설정** > **SQL 서식**에서 변경할 수 있습니다.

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

## 매크로
menu: 편집 > 매크로

편집기에서 누른 키를 기록해 두고 다시 실행할 수 있습니다.

1. **매크로** > **매크로 기록 시작 또는 중지**를 선택합니다.
2. 키보드로 텍스트를 편집합니다.
3. 상태 표시줄에서 **매크로 기록 중**을 클릭하고, 매크로를 저장하려면 이름을 입력합니다.

방금 기록한 매크로를 반복하려면 **마지막 매크로 실행**을 선택합니다. 저장한 매크로는 **매크로 실행…**에서 선택합니다.

## Vim 모드

편집기에서 Vim 키를 사용하려면 **설정** > **SQL 편집기**에서 **Vim 모드**를 체크합니다. 현재 모드는 상태 표시줄에 표시됩니다.

| | |
| --- | --- |
| `is` `as` | 커서 위치의 SQL 문. 예: `dis`, `yas` |
| `gc` | 주석 처리 또는 해제. 한 줄은 `gcc` |
| `gd` | 정의로 이동 |
| `/` `?` | 아래쪽 또는 위쪽으로 검색 |
| `:s` `:%s` | 현재 줄 또는 전체 텍스트에서 바꾸기 |
| `:w` `:q` `:wq` | 탭 저장, 닫기, 저장 후 닫기 |

Windows와 Linux의 일반 모드와 비주얼 모드에서는 `Ctrl+B`, `Ctrl+D`, `Ctrl+F`, `Ctrl+R`, `Ctrl+U`, `Ctrl+V`가 Vim 키로 동작합니다.

## 긴 스크립트

SQL 문이 많은 스크립트에서는 {editor.statements} 키를 눌러 SQL 문 목록을 열 수 있습니다. 다음 SQL 문으로 이동하려면 {editor.next-statement} 키를 누릅니다.

SQL 문을 접으려면 줄 옆의 화살표를 클릭합니다. `-- region`과 `-- endregion` 사이의 줄은 하나로 묶어 접을 수 있습니다.
