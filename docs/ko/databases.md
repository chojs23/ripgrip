# 지원하는 데이터베이스

데이터 조회와 수정, 쿼리 실행, 차트, 내보내기는 지원하는 모든 데이터베이스에서 사용할 수 있습니다. 그 밖의 기능은 다음 표와 같이 데이터베이스마다 다릅니다. [MongoDB](mongodb), [Redis](redis), [DynamoDB](dynamodb)의 기능은 각 페이지를 참고하세요.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | DuckDB | ClickHouse | SQL Server |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [실행한 변경 되돌리기](safe-changes#undo) | 지원 | 지원 | | 지원 | 지원 | 지원 | | 지원 |
| [실행 계획 측정](plans#measure) | 지원 | 지원 | | 지원 | | 지원 | | 지원 |
| [디버거](debugger) | 지원 | | | | | | | |
| [창에서 테이블 수정](schemas) | 지원 | 지원 | 일부 지원 | 지원 | 지원 | 지원 | 일부 지원 | 지원 |
| [다이어그램](diagrams) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |
| [구조 비교](compare#structure) | 지원 | 지원 | | 지원 | 지원 | 지원 | | 지원 |
| [SQL 파일 데이터 소스](data-sources#sql-files) | 지원 | 지원 | 일부 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |
| [덤프](import-export#dumps) | 지원 | 지원 | | 지원 | 지원 | 지원 | | 지원 |
| [테스트 데이터](test-data) | 지원 | 지원 | | 지원 | 지원 | 지원 | 지원 | 지원 |
| [데이터에서 찾기](search#in-data) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |
| [데이터베이스 점검](check) | 지원 | 지원 | | 지원 | 지원 | | | 지원 |
| [사용자와 권한](permissions) | 지원 | 지원 | | 지원 | | | | 지원 |
| [잠금](status#locks) | 지원 | 지원 | 지원 | 지원 | | | | 지원 |
| [여러 데이터 소스 조회](data-sources#joined) | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 | 지원 |

## 테스트한 버전

ripgrip은 PostgreSQL 17, CockroachDB 25.4, ClickHouse 24.8~26.12, MySQL 8.4, MariaDB 10.6과 11.8, SQL Server 2022, MongoDB 8, Redis 5~8, DynamoDB Local에서 테스트했습니다.

Redshift는 공식 문서를 기준으로 개발했으며, 실제 클러스터에서는 아직 테스트하지 않았습니다.

## DuckDB

DuckDB 2.0은 ripgrip에 포함되어 있습니다. 파일을 선택하거나, 메모리에서 작업하려면 **파일**을 비워 둡니다. 메모리에 만든 테이블은 ripgrip을 종료하면 삭제됩니다.

: ripgrip에서 DuckDB 파일을 열어 둔 동안에는 다른 프로그램에서 그 파일을 열 수 없습니다. 읽기만 하는 프로그램과 함께 사용하려면 데이터 소스의 옵션 페이지에서 **읽기 전용**을 체크합니다.

## ClickHouse

ClickHouse에는 HTTP로 연결합니다. 포트는 8123이고, TLS를 사용하면 8443입니다.

테이블 탭에서 행을 편집할 수 있습니다. ClickHouse에는 트랜잭션이 없어서 변경 내용이 하나씩 저장됩니다. 정렬 키 컬럼과, 내용이 똑같은 행이 여러 개인 경우는 변경할 수 없습니다.

: 26.3 이전 버전의 ClickHouse는 옵션에서 다른 **시간대**를 선택해도 저장된 시각을 서버의 시간대로 표시합니다.

## 인증 방식

사용자 이름과 비밀번호로 로그인합니다. 서버에서 지원하는 경우 인증서로도 로그인할 수 있습니다. SSH를 통한 연결은 모든 데이터베이스에서 사용할 수 있습니다.

SQL Server에서는 데이터 소스 옵션 탭의 **로그인 방법**에서 다음 방식도 선택할 수 있습니다.

- **Azure CLI**: `az`에 로그인한 Microsoft Entra 계정
- **브라우저 (Entra ID)**: 브라우저에서 선택한 Microsoft Entra 계정. 리디렉션 URI가 `http://localhost`인 앱의 클라이언트 ID가 필요합니다
- **서비스 주체**: Microsoft Entra 앱의 클라이언트 ID와 클라이언트 암호
- **Windows 계정**: 현재 사용자의 계정(Windows)
- **Kerberos**: `kinit`으로 받은 티켓(macOS, Linux)

Microsoft Entra와 Windows 계정 로그인은 Azure SQL과 실제 Windows 도메인에서 아직 테스트하지 않았습니다.

RDS와 Redshift의 IAM 인증은 지원하지 않습니다.
