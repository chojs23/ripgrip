# 지원하는 데이터베이스

데이터 조회와 수정, 쿼리, 차트, 내보내기는 지원하는 모든 데이터베이스에서 사용할 수 있습니다. 그 밖의 기능은 데이터베이스에 따라 다릅니다. [MongoDB](mongodb), [Redis](redis), [DynamoDB](dynamodb)는 각 페이지를 참고하세요.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [실행한 변경 되돌리기](safe-changes#undo) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [실행 계획 측정](plans#measure) | 지원 | 지원 | | 지원 | | 지원 |
| [디버거](debugger) | 지원 | | | | | |
| [창에서 테이블 수정](schemas) | 지원 | 지원 | 일부 지원 | 지원 | 지원 | 지원 |
| [다이어그램](diagrams) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |
| [구조 비교](compare#structure) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [덤프](import-export#dumps) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [테스트 데이터](test-data) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [데이터에서 찾기](search#in-data) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |
| [데이터베이스 점검](check) | 지원 | 지원 | | 지원 | 지원 | 지원 |
| [사용자와 권한](permissions) | 지원 | 지원 | | 지원 | | 지원 |
| [잠금](status#locks) | 지원 | 지원 | 지원 | 지원 | | 지원 |
| [여러 데이터 소스 조회](data-sources#joined) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |

## 테스트한 버전

PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6과 11.8, SQL Server 2022, MongoDB 8, Redis 5~8, DynamoDB Local에서 테스트했습니다.

Redshift는 공식 문서를 기준으로 구현했으며, 실제 클러스터에서는 아직 테스트하지 않았습니다.

## 인증 방식

사용자와 비밀번호로 로그인합니다. 서버가 지원하면 인증서도 사용할 수 있으며, SSH 연결은 모든 데이터베이스에서 지원합니다. Windows 로그인, Kerberos, Microsoft Entra, RDS와 Redshift의 IAM 인증은 지원하지 않습니다.
