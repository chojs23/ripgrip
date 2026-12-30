# DynamoDB

## 연결

AWS 프로필과 리전을 선택하거나 액세스 키를 입력합니다. DynamoDB Local의 엔드포인트는 `http://localhost:8000`입니다.

## 항목

항목은 [테이블](editing)의 행과 같은 방법으로 수정합니다. 속성을 추가하려면 **새 속성**을 누르고, 속성을 삭제하려면 셀을 비웁니다.

: 한 번에 최대 100개 항목을 반영할 수 있습니다. 키 속성은 변경할 수 없습니다.

## 콘솔

콘솔에서는 PartiQL을 사용합니다.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

조건에 테이블이나 인덱스의 키가 없으면 DynamoDB가 테이블 전체를 읽으며, AWS는 읽은 데이터만큼 요금을 청구합니다.

테이블의 크기, 인덱스, 용량은 [서버 상태](status)에서 확인할 수 있습니다.
