# MongoDB
컬렉션은 테이블처럼 보이고, 콘솔에서는 Mongo 셸 명령을 씁니다.

## 컬렉션

문서 위의 두 칸은 `find`와 `sort`이고 문법도 같습니다. 셀을 수정하고 필드를 추가하거나 삭제한 뒤 [테이블](editing)처럼 반영합니다. 객체나 배열이 든 셀은 값 창에서 열립니다.

![문서가 다섯 개인 컬렉션](mongodb)

: 레플리카 세트가 아니면 MongoDB에는 트랜잭션이 없습니다. 이때는 변경을 하나씩 차례로 저장합니다.

## 콘솔

`db.orders.find({status: "new"}).sort({total: -1})`처럼 이어진 호출을 한 번에 하나씩 실행합니다. `show collections`, `use store` 같은 명령도 됩니다. JavaScript 콘솔은 아니라서 변수와 반복문은 쓸 수 없습니다.

![집계와 결과](mongodb-console)

## 가져오기와 내보내기

JSON 파일은 `mongoexport`와 같은 형식이라 날짜와 id의 타입이 그대로 남습니다.
