# 시작하기

## 설치

| 운영체제 | 다운로드 | |
| --- | --- | --- |
| macOS | [Apple Silicon](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-arm64.dmg), [Intel](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-x86_64.dmg) | 파일을 열고 ripgrip을 응용 프로그램 폴더로 드래그합니다 |
| Windows | [.exe](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64-setup.exe), [.zip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64.zip) | 설치 프로그램을 실행하거나, .zip 파일의 압축을 풀고 `ripgrip.exe`를 실행합니다 |
| Linux | [.deb](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.deb), [.AppImage](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.AppImage) | 패키지를 설치하거나, AppImage 파일에 실행 권한을 준 다음 실행합니다 |

macOS에서는 [Homebrew](https://brew.sh)로도 설치할 수 있습니다.

```
brew install --cask chojs23/tap/ripgrip
```

ripgrip은 Apple의 공증을 받지 않은 앱입니다. Homebrew로 설치하면 앱의 격리 속성이 제거되어 아래의 보안 경고가 표시되지 않습니다.

ripgrip을 처음 열면 macOS와 Windows에서 보안 경고가 표시됩니다. 다음과 같이 엽니다.

- macOS: 시스템 설정 > 개인정보 보호 및 보안에서 “그래도 열기”를 클릭합니다.
- Windows: “추가 정보”를 클릭한 다음 “실행”을 클릭합니다.

소스에서 직접 빌드하려면 [rustup](https://rustup.rs)을 설치한 다음, 소스 폴더에서 다음 명령을 실행합니다.

```
cargo run --release
```

## 데이터베이스 연결
menu: 파일 > 데이터 소스
key: sources

데이터베이스에 연결하려면 먼저 연결 정보를 데이터 소스로 추가합니다.

1. **새 데이터 소스**를 클릭합니다.
2. 데이터베이스 종류를 선택합니다.
3. 호스트, 사용자, 비밀번호를 입력합니다. 연결 URL이 있으면 **URL**에 붙여 넣어도 됩니다.
4. **연결 테스트**를 클릭합니다.
5. **확인**을 클릭합니다.

SQLite와 DuckDB 파일은 데이터 소스를 추가하지 않아도 열 수 있습니다. 파일을 창으로 드래그하거나 ripgrip으로 엽니다.

: SSH, TLS 등 다른 연결 옵션은 [데이터 소스](data-sources)를 참고하세요.

## 테이블 열기

탐색기에서 데이터 소스를 펼치고 테이블을 더블클릭하면 데이터가 표시됩니다.

- 데이터를 정렬하려면 컬럼 이름을 클릭합니다.
- 값을 수정하려면 셀을 더블클릭합니다. 수정한 내용은 [반영](editing#submit)해야 데이터베이스에 저장됩니다.

## 쿼리 실행
menu: 실행 > 실행 또는 반영
key: run

1. {console.new} 키를 눌러 콘솔을 엽니다.
2. 쿼리를 입력합니다.
3. {run} 키를 누릅니다.

커서가 있는 쿼리가 실행되고, 결과가 콘솔 아래에 표시됩니다.

![콘솔의 쿼리와 실행 결과](overview)

## 테이블과 명령 찾기
key: go-to commands

{go-to} 키를 누르고 이름의 일부를 입력하면 테이블, 컬럼, 콘솔, 파일을 찾을 수 있습니다. 명령이나 설정을 찾으려면 {commands} 키를 누릅니다.
