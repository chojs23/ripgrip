# DynamoDB
테이블과 항목을 보고, 콘솔에서는 PartiQL을 씁니다.

## 연결

AWS 프로필과 리전을 고르거나 액세스 키를 적습니다. DynamoDB Local의 엔드포인트는 `http://localhost:8000`입니다.

## 항목

[테이블](editing)의 행처럼 수정합니다. **새 속성**으로 속성을 추가하고, 셀을 비우면 속성이 없어집니다.

: 한 번에 100개까지 반영합니다. 키 속성은 바꿀 수 없습니다.

## 콘솔

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

조건에 테이블이나 인덱스의 키가 없으면 DynamoDB는 테이블 전체를 읽고, 그만큼 요금이 나옵니다.

테이블의 크기, 인덱스, 용량은 [서버 상태](status)에 나옵니다.
