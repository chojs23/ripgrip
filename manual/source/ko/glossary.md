# 용어

DDL
: 데이터 정의 언어(data definition language). 테이블, 뷰 등의 개체를 만드는 SQL입니다.

MCP
: Model Context Protocol. AI 도구가 다른 프로그램에 접근할 때 사용하는 프로토콜입니다. [MCP 서버](mcp)를 참고하세요.

SQL 문법 #dialect
: 데이터베이스마다 다른 SQL의 문법. 데이터 소스의 종류에 따라 자동으로 선택됩니다.

가상 외래 키 #virtual-foreign-key
: [ripgrip에만](tables#follow) 저장되는 테이블 사이의 연결입니다.

데이터 소스 #data-source
: 저장된 데이터베이스 연결입니다. [데이터 소스](data-sources)를 참고하세요.

매개변수 #parameter
: `:name`처럼 쿼리에서 값이 들어갈 자리입니다. 값은 [쿼리를 실행할 때](console#parameters) 입력합니다.

문장 #statement
: 세미콜론으로 끝나는 하나의 SQL 명령입니다.

문장 틀 #template
: [이름](editor#templates)을 입력해서 넣는 SQL 구문입니다. 빈칸을 포함할 수 있습니다.

반영 #submit
: 테이블에서 변경한 내용을 데이터베이스에 저장하는 것입니다.

반영하지 않은 변경 #pending-changes
: 테이블에서 변경했지만 아직 [반영](editing#submit)하지 않은 내용입니다.

세션 #session
: 서버와의 연결입니다. 세션마다 설정, 임시 테이블, 트랜잭션이 따로 관리됩니다.

스키마 #schema
: 데이터베이스 안에서 테이블을 묶는 단위입니다. MySQL에서는 스키마와 데이터베이스가 같습니다.

실행 계획 #plan
: 서버가 쿼리를 처리하는 단계입니다. [실행 계획](plans)을 참고하세요.

여러 데이터 소스 #joined-data-source
: [여러 데이터 소스](data-sources#joined)를 쿼리 하나로 조회하는 데이터 소스입니다.

잠금 #lock
: 다른 세션이 테이블이나 행을 동시에 변경하지 못하게 하는 기능입니다. [잠금](status#locks)을 참고하세요.

추가한 폴더 #attached-folder
: [파일](files#folders) 패널에 표시되는 컴퓨터의 폴더입니다.

콘솔 #console
: 데이터 소스에서 실행할 SQL을 작성하는 곳입니다. [쿼리 콘솔](console)을 참고하세요.

트랜잭션 #transaction
: 함께 커밋되거나 함께 롤백되는 문장의 묶음입니다.
