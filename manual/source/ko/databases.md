# 지원하는 데이터베이스
데이터베이스마다 되는 기능.

둘러보기, 쿼리, 수정, 차트, 내보내기는 모든 데이터베이스에서 됩니다. [MongoDB](mongodb), [Redis](redis), [DynamoDB](dynamodb)는 따로 설명합니다. 나머지는 이렇습니다.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [실행한 변경 되돌리기](safe-changes#undo) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [실행 계획 측정](plans#measure) | 지원 | 지원 | | 지원 | | 지원 |
| [디버거](debugger) | 지원 | | | | | |
| [창에서 테이블 수정](schemas) | 지원 | 지원 | 일부 | 지원 | 지원 | 지원 |
| [다이어그램](diagrams) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |
| [구조 비교](compare#structure) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [덤프](import-export#dumps) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [테스트 데이터](test-data) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [데이터에서 찾기](search#in-data) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |
| [데이터베이스 점검](check) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [사용자와 권한](permissions) | 지원 | 지원 | | 지원 | | 지원 |
| [잠금](status#locks) | 지원 | 지원 | 지원 | 지원 | | 지원 |
| [여러 데이터 소스 조회](data-sources#joined) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |

## 버전

PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6과 11.8, SQL Server 2022, MongoDB 8, Redis 5~8, DynamoDB Local에서 테스트했습니다.

## Redshift

Redshift 지원은 공식 문서를 보고 만들었습니다. 실제 클러스터에서는 아직 써 보지 못했습니다.

## 로그인 방식

사용자와 비밀번호, SSH는 모든 데이터베이스에서 됩니다. 인증서는 서버가 지원하면 됩니다. Windows 로그인, Kerberos, Microsoft Entra, RDS와 Redshift의 IAM 로그인은 지원하지 않습니다.
