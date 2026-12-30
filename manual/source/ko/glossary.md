# 용어

DDL
: 데이터 정의 언어(Data Definition Language). 테이블, 뷰 등의 개체를 만드는 SQL입니다.

MCP
: Model Context Protocol. AI 도구가 다른 프로그램과 연결할 때 사용하는 프로토콜입니다. [MCP 서버](mcp)를 참고하세요.

SQL 문 #statement
: 세미콜론으로 끝나는 하나의 SQL 명령입니다.

SQL 문법 #dialect
: 데이터베이스마다 조금씩 다른 SQL의 문법입니다. 데이터 소스의 종류에 따라 자동으로 선택됩니다.

가상 외래 키 #virtual-foreign-key
: [ripgrip에만](tables#follow) 저장되는 테이블 사이의 관계입니다.

데이터 소스 #data-source
: 데이터베이스 연결에 필요한 정보입니다. [데이터 소스](data-sources)를 참고하세요.

매개변수 #parameter
: 쿼리에서 `:name`처럼 값이 들어갈 자리입니다. 값은 [쿼리를 실행할 때](console#parameters) 입력합니다.

문장 틀 #template
: [짧은 이름](editor#templates)으로 입력할 수 있는 SQL 템플릿입니다.

반영 #submit
: 테이블에서 변경한 내용을 데이터베이스에 저장하는 것입니다.

반영하지 않은 변경 #pending-changes
: 테이블에서 변경했지만 아직 [반영](editing#submit)하지 않은 내용입니다.

세션 #session
: 데이터베이스 서버와의 연결입니다. 세션마다 별도의 설정, 임시 테이블, 트랜잭션을 가집니다.

스키마 #schema
: 데이터베이스 안에서 테이블을 묶는 단위입니다. MySQL에서는 스키마와 데이터베이스가 같습니다.

실행 계획 #plan
: 데이터베이스가 쿼리를 처리하는 순서와 방법입니다. [실행 계획](plans)을 참고하세요.

여러 데이터 소스 #joined-data-source
: [여러 데이터 소스](data-sources#joined)의 테이블을 쿼리 하나로 조회할 수 있는 데이터 소스입니다.

잠금 #lock
: 여러 세션이 같은 테이블이나 행을 동시에 변경하지 못하게 하는 기능입니다. [잠금](status#locks)을 참고하세요.

추가한 폴더 #attached-folder
: [파일](files#folders) 패널에 추가한 컴퓨터의 폴더입니다.

콘솔 #console
: 데이터 소스에서 실행할 SQL을 작성하는 편집기입니다. [쿼리 콘솔](console)을 참고하세요.

트랜잭션 #transaction
: 함께 커밋하거나 롤백하는 SQL 문의 묶음입니다.
