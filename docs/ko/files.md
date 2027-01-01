# 파일

## 파일 열기와 저장
menu: 파일 > SQL 파일 열기
key: file.open file.save

SQL 파일을 열어 콘솔처럼 편집하고 실행할 수 있습니다. 파일을 창으로 드래그하거나 터미널, 파일 관리자에서 열 수도 있습니다. 파일을 실행할 데이터 소스는 편집기 오른쪽 아래에서 선택합니다.

다른 프로그램에서 파일을 변경하면 파일을 자동으로 다시 불러옵니다. ripgrip에서도 파일을 수정한 경우에는 어느 쪽을 유지할지 선택할 수 있습니다.

상태 표시줄에는 파일의 인코딩과 줄바꿈 형식이 표시됩니다. 변경하려면 해당 항목을 클릭합니다.

## 폴더
menu: 파일 > 폴더 붙이기

SQL 파일이 있는 폴더를 추가하면 **파일** 패널에 표시됩니다. 패널에서 파일을 만들고, 이름을 변경하고, 삭제할 수 있습니다.

폴더의 SQL 파일을 항상 같은 데이터 소스에서 실행하려면 폴더를 마우스 오른쪽 버튼으로 클릭하고 **데이터 소스**를 선택합니다. 파일마다 따로 지정할 수도 있습니다.

## 데이터 파일 조회
menu: 파일 > 데이터 파일 조회

Parquet, CSV, JSON 파일을 데이터베이스로 가져오지 않고 SQL로 조회할 수 있습니다. 파일을 선택하거나, **파일** 패널에서 파일을 마우스 오른쪽 버튼으로 클릭하고 **SQL로 조회**를 선택합니다. Parquet 파일은 창으로 드래그해도 됩니다.

![Parquet 파일을 조회하는 쿼리](data-files)

파일은 [DuckDB](databases#duckdb)로 읽습니다. 쿼리에서 테이블 대신 파일 경로를 입력합니다. `'/data/sales-*.parquet'`처럼 이름의 일부를 `*`로 쓸 수 있습니다.

## CSV 파일을 표로 편집

CSV 파일을 표로 편집할 수 있습니다. 파일을 열고 **표로 편집**을 클릭합니다. 셀을 수정하거나 행을 추가, 삭제한 다음 {file.save} 키를 눌러 파일을 저장합니다.

: 모든 줄의 필드 수가 같아야 합니다. 파일 크기는 최대 100MB입니다.

## 이전 내용 복원
menu: 편집 > 이전 내용

콘솔과 파일을 이전 내용으로 복원할 수 있습니다. 이전 내용은 30일 동안 보관되며, 1분에 최대 하나씩 저장됩니다. 현재 내용과 비교해 일부 줄만 복원하거나 전체를 복원할 수 있습니다.

삭제한 파일을 복원하려면 같은 이름으로 빈 파일을 만든 다음 이전 내용을 엽니다.

## 명령줄

터미널에서 파일을 열거나 비교하거나 병합하고, SQL을 검사하고, SQL 서식을 적용하고, 데이터 소스를 관리할 수 있습니다.

```
ripgrip report.sql --line 20
ripgrip diff old.sql new.sql
ripgrip merge ours.sql theirs.sql base.sql merged.sql
ripgrip inspect queries/
ripgrip format report.sql
ripgrip sources
```

전체 명령과 옵션을 보려면 `ripgrip --help`를 입력합니다.

macOS에서는 먼저 프로그램의 링크를 만듭니다.

```
sudo ln -s /Applications/ripgrip.app/Contents/MacOS/ripgrip /usr/local/bin/ripgrip
```

ripgrip을 Git의 편집기로 사용하려면 다음 명령을 입력합니다.

```
git config --global core.editor "ripgrip --wait"
```

Git의 병합 충돌을 ripgrip에서 해결하려면 다음 명령을 입력합니다. 그런 다음 `git mergetool -t ripgrip`을 사용합니다.

```
git config --global mergetool.ripgrip.cmd 'ripgrip merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.ripgrip.trustExitCode true
```
