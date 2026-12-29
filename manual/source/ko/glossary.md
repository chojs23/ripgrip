# 용어
이 설명서와 ripgrip에서 쓰는 말.

DDL
: 테이블이나 뷰 같은 객체를 만드는 SQL. 데이터 정의 언어(data definition language)의 줄임말입니다.

MCP
: Model Context Protocol. AI 도구가 다른 프로그램을 쓰는 방식입니다. [MCP 서버](mcp)를 보세요.

SQL 문법 #dialect
: 데이터베이스마다 조금씩 다른 SQL. ripgrip은 데이터 소스를 보고 맞춥니다.

가상 외래 키 #virtual-foreign-key
: 두 테이블 사이의 연결. [ripgrip 안에만](tables#follow) 저장됩니다.

데이터 소스 #data-source
: 저장해 둔 데이터베이스 연결. [데이터 소스](data-sources)를 보세요.

매개변수 #parameter
: 쿼리 안의 `:name` 같은 빈칸. [실행할 때](console#parameters) 값을 묻습니다.

문장 #statement
: 세미콜론까지의 완전한 SQL 명령 하나.

문장 틀 #template
: [짧은 이름](editor#templates)으로 넣는, 빈칸이 있는 SQL 조각.

반영 #submit
: 테이블에서 바꾼 내용을 데이터베이스에 저장하는 것.

반영하지 않은 변경 #pending-changes
: 테이블에서 바꿨지만 아직 [반영](editing#submit)하지 않은 내용.

붙인 폴더 #attached-folder
: [파일](files#folders) 패널에 나오는 내 컴퓨터의 폴더.

세션 #session
: 서버와 맺은 연결 하나. 설정, 임시 테이블, 트랜잭션을 따로 가집니다.

스키마 #schema
: 데이터베이스 안에서 테이블을 묶는 이름. MySQL에서는 스키마와 데이터베이스가 같습니다.

실행 계획 #plan
: 서버가 쿼리에 답하는 단계. [실행 계획](plans)을 보세요.

여러 데이터 소스 #joined-data-source
: 다른 데이터 소스 여러 개를 [쿼리 하나로](data-sources#joined) 읽는 데이터 소스.

잠금 #lock
: 다른 세션이 동시에 바꾸지 못하도록 테이블이나 행을 잡아 두는 것. [잠금](status#locks)을 보세요.

콘솔 #console
: 데이터 소스에 딸린 SQL 작성 공간. 저절로 저장됩니다. [쿼리 콘솔](console)을 보세요.

트랜잭션 #transaction
: 함께 적용되거나 함께 취소되는 문장 묶음.
