# MongoDB

## 컬렉션

컬렉션은 테이블 형태로 표시됩니다. 위쪽의 두 칸에 `find`와 `sort` 문법으로 조건과 정렬 순서를 입력합니다. 셀을 수정하고 필드를 추가하거나 삭제한 다음 [테이블](editing)과 같은 방법으로 반영합니다. 객체와 배열은 값 창에서 열립니다.

![조건과 정렬 순서를 지정한 컬렉션](mongodb)

: MongoDB는 레플리카 세트에서만 트랜잭션을 지원합니다. 다른 서버에서는 변경 내용이 하나씩 저장됩니다.

## 콘솔

`db.orders.find({status: "new"}).sort({total: -1})` 같은 Mongo 셸 명령과 `show collections`, `use store` 같은 명령을 실행할 수 있습니다. JavaScript의 변수와 반복문은 지원하지 않습니다.

![집계 명령과 결과](mongodb-console)

## 가져오기와 내보내기

JSON 파일은 `mongoexport`와 같은 형식을 사용하므로 날짜와 id의 타입이 유지됩니다.
