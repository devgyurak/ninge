<!-- Korean translation of README.md (approved). README.md is canonical; change both together. -->

<div align="center">

<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/ninge-lockup-white.svg">
    <img src="docs/logo/ninge-lockup.svg" alt="ninge" width="360">
  </picture>
</h1>

**Rust로 처음부터 만든, 터미널 네이티브 듀얼 스크린 휴대용 게임기 에뮬레이터**

[![CI](https://github.com/devgyurak/ninge/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/devgyurak/ninge/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
[![Rust 1.99.1](https://img.shields.io/badge/rust-1.99.1-orange?logo=rust)](rust-toolchain.toml)
[![Terminals: Ghostty · kitty](https://img.shields.io/badge/terminals-Ghostty%20%C2%B7%20kitty-informational)](#실행)
[![Last commit](https://img.shields.io/github/last-commit/devgyurak/ninge/develop)](https://github.com/devgyurak/ninge/commits/develop)

[바로 해 보기](#바로-해-보기) · [현재 상태](#현재-상태) · [설치](#설치) · [실행](#실행) · [문서](#문서) · [기여](#기여) ·
[English](README.md)

<img src="docs/images/corvane.gif" width="640" alt="Ghostty 창에서 실행 중인 ninge: 위 화면에는 3D 슈팅 게임, 아래 화면에는 레이더, 옆에는 레지스터와 역어셈블">

<sub>오픈 소스 게임 [Corvane](https://github.com/devgyurak/cleancart.nds/tree/main/games/corvane)이 Ghostty에서 데모를 플레이하는 모습.</sub>

</div>

**ninge**("닌지"라고 읽습니다. 두 화면을 잇는 경첩, *hinge*를 비튼 이름입니다)는 Nintendo
DS 호환 휴대용 게임기를 터미널 안에서 에뮬레이션합니다. 두 화면을 kitty 그래픽 프로토콜로
그리기 때문에 **Ghostty와 kitty**에서만 동작합니다. 코어는 다른 에뮬레이터를 이식하거나 감싼 것이
아니라 따로 구현한 것이며, BIOS나 펌웨어 덤프 없이 부팅합니다.

ninge는 Claude Code와 함께 개발합니다. 병합 커밋을 빼면 거의 모든 커밋에 Claude가 공동 작성자로 들어 있습니다. 코드의
출처에 대해 이것이 무엇을 뜻하는지는 [만드는 방법](#만드는-방법)에 적었습니다.

## 바로 해 보기

가지고 있는 ROM이 없어도 됩니다. [Corvane](https://github.com/devgyurak/cleancart.nds/tree/main/games/corvane)은 ninge 메인테이너가 만드는
홈브루 모음 [cleancart.nds](https://github.com/devgyurak/cleancart.nds)에 들어 있는 오픈 소스(Apache-2.0) 3D 슈팅 게임입니다.

3D와 소리는 0.4.0부터 나옵니다. 0.4.0이 crates.io에 올라오기 전에는 아래 첫 줄 대신
`cargo install --git https://github.com/devgyurak/ninge --branch develop ninge`을 쓰세요.
Linux에서는 [시스템 패키지](#설치)를 먼저 설치해야 합니다. 그다음 Ghostty나 kitty에서 실행하세요.

```sh
cargo install ninge
curl -LO https://github.com/devgyurak/cleancart.nds/releases/download/corvane-v1.0.0/corvane-v1.0.0.zip
unzip corvane-v1.0.0.zip -d corvane
ninge corvane/corvane.nds
```

`X`가 A(발사), `Z`가 B(부스트)이고, 방향키로 움직이며 Enter가 Start입니다. 타이틀 화면에서 20초 동안
그대로 두면 게임이 저절로 플레이됩니다.

## 현재 상태

ninge는 초기 단계입니다. 작업은 [`docs/PLAN.md`](docs/PLAN.md)의 단계(phase)를 따르고, 지금
단계는 [`docs/STATUS.md`](docs/STATUS.md)에 있습니다.

| 지금 되는 것 | 아직 안 되는 것 |
|---|---|
| 두 CPU(ARMv5TE, ARMv4T)와 결정적(deterministic) 이벤트 스케줄러 | 성능 작업: 이후 단계에서 진행하므로, 프로그램이 제 속도보다 느릴 수 있음 |
| 두 화면의 2D: 배경, 스프라이트, 윈도우, 블렌딩, 디스플레이 캡처 | 디버거의 나머지: 중단점과 단계 실행, 메모리, 비디오 메모리, 이벤트 보기 |
| 3D: 지오메트리 엔진과 소프트웨어 래스터라이저(텍스처, 조명, 그림자, 안개, 외곽선, 안티앨리어싱) | 두 화면을 위아래로 놓는 것 외의 레이아웃 |
| 사운드: 16채널(PCM, ADPCM, PSG, 노이즈)과 캡처. 기본 출력 장치로 재생하며, 이 장치가 실행 속도도 정함 | 본체끼리의 근거리 무선 플레이 |
| 키보드, 게임패드, 마우스 입력과 터치스크린, 마이크, 덮개 | |
| 카트리지 읽기, 세이브 칩(EEPROM, FLASH, FRAM)과 세이브 파일 | |
| 실시간 시계(호스트 시계에 맞춤) | |
| HLE BIOS 호출, 직접 부팅, 합성 펌웨어: 덤프 불필요 | |
| 프로그램의 인터넷 접속. 옵션을 줄 때만 켜지며, 새 기능이라 실제 프로그램으로는 거의 시험하지 못함 | |
| 기초 디버거: 레지스터, 역어셈블, 3D 명령, 폴리곤 와이어프레임 | |

이 표는 `develop` 브랜치 기준입니다. 배포된 릴리스는 이보다 오래됐을 수 있으며, 릴리스별로
되는 것과 안 되는 것은 [`docs/release-notes/`](docs/release-notes/)에 있습니다.

## 설치

Rust가 필요합니다. CI는 [`rust-toolchain.toml`](rust-toolchain.toml)에 고정한 버전을
씁니다. 0.1.0부터는 crates.io에서 설치할 수 있습니다.

```sh
cargo install ninge
```

저장소를 클론했다면:

```sh
cargo install --locked --path crates/frontend
```

macOS(Apple Silicon 우선)와 Linux를 지원하고, Windows는 지원 예정입니다. Linux에서는 게임패드
지원에 libudev 헤더가, 소리 출력에 ALSA 헤더가 필요하므로 `libudev-dev`, `libasound2-dev`,
`pkg-config`(Debian·Ubuntu 패키지 이름)를 먼저 설치하세요.

## 실행

Ghostty나 kitty를 열고:

```sh
ninge                       # 시작 화면
ninge path/to/program.nds   # ROM 바로 실행
```

시작 화면에서는 ROM을 창에 끌어다 놓고 Enter를 누르면 실행됩니다. 세이브 파일과 세이브 칩, 음량,
네트워크와 DNS 서버, 아래 옵션들도 여기서 정합니다. `.sav` 파일을 끌어다 놓으면 세이브로 쓰고,
따로 정하지 않으면 ROM 옆의 `.sav` 파일을 씁니다.

이 설정과 최근에 실행한 프로그램은 `~/Library/Application Support`(macOS) 또는 `~/.config`(Linux)
아래의 `ninge/start.conf`에 저장됩니다. 시작 화면에만 적용되며, `ninge program.nds`는 옵션에 적은
대로만 실행합니다. 그 프로그램에서 시작 화면으로 나가면 옵션이 화면에 그대로 남지만 저장되지는
않고, 화면에서 직접 바꾼 것만 저장됩니다.

`--volume 60`은 음량을 60%로 시작합니다.

소리는 기본 출력 장치로 재생하고, 그 장치의 클록에 실행 속도를 맞춥니다. `--no-audio`를 주거나 장치를
열 수 없으면 아무 소리도 내지 않고 본체의 프레임 속도(약 59.83Hz)로 실행합니다.

`--focus-pause`를 주면 터미널이 포커스를 잃는 동안 ninge는 소리를 포함해 일시정지하고,
포커스가 돌아오면 이어서 실행합니다.

3D 스캔라인은 스레드 풀에서 그립니다. ninge는 시작할 때 0.5초쯤 몇 가지 개수를 재서, 그 순간의
컴퓨터에서 끊김이 적은 개수를 권장합니다. 다른 프로그램이 코어를 쓰고 있으면 적은 수나 1이 나올 때가
많습니다. 따로 정하지 않으면 이 권장값을 씁니다. 권장값은 시작 화면에 나오고, 거기서 또는
`--3d-threads N`으로 다른 개수(1~64)를 정할 수 있습니다. `1`이면 에뮬레이션 스레드 하나로만 그립니다. 화면은 개수와 상관없이 같습니다.

화면 옆 패널은 지난 1초 동안 실행이 얼마나 따라가고 있는지 보여줍니다: 속도, 가장 오래 걸린 프레임의
시간(약 16.7ms를 넘으면 끊길 수 있습니다), 시작한 뒤로 소리가 비었던 시간(일시정지는 빼고, 소리 장치가 있을 때만), 3D 스레드 수입니다.

### 네트워크

```sh
ninge --network program.nds                    # 본체의 Wi-Fi를 인터넷에 연결
ninge --network --dns 192.0.2.53 program.nds   # 시스템 대신 이 네임 서버에 질의
```

네트워크는 옵션을 줄 때만 켜집니다. `--network`를 주면 본체가 설정에 이미 등록된 `ninge`라는
액세스 포인트를 찾고, ninge는 프로그램의 통신을 관리자 권한 없이 일반 소켓으로 전달합니다.
프로그램은 인터넷과, 홈서버처럼 같은 네트워크에 있는 다른 기기에 접속할 수 있으므로 믿을 수 있는
프로그램에만 켜세요. ninge를 실행하는 컴퓨터 자신과, 본체의 내부 네트워크가 쓰는 `10.0.0.`으로
시작하는 주소에는 접속할 수 없습니다. IPv4만 지원하며 `ping`에는 응답이 없습니다.

본체의 네트워크 설정은 사용자마다 새로 만든 하드웨어 주소와 함께 모든 프로그램이 공유하는 파일
하나에 저장됩니다. 위치는 `~/Library/Application Support`(macOS) 또는 `~/.local/share`(Linux)
아래의 `ninge/network.bin`이고, `--network-settings PATH`로 다른 파일을 지정합니다. 게임이 쓰던
온라인 서비스는 종료되었을 수 있습니다. ninge는 대체 서버를 안내하지 않으며, 본체끼리의 근거리
무선 플레이는 지원하지 않습니다.

`--record`를 함께 쓰면 네트워크에서 받은 모든 내용과 설정도 로그에 남습니다. 프로그램이 어딘가에
로그인했다면 그 로그를 공유하지 마세요.

**알려진 한계: macOS의 Ghostty에서 탭이나 창 닫기.** Ghostty는 닫기를 되돌릴 수 있도록 닫힌
탭의 프로그램을 `undo-timeout`(기본 5초) 동안 살려 두었다가 그 뒤에 종료합니다. 그래서 ninge는
그동안 소리를 포함해 계속 실행됩니다. 이 사이에 ninge가 받는 것은 다른 탭으로 옮겨 갈 때와
같은 포커스 잃음 알림뿐이라, 닫기와 탭 전환을 구분할 수 없습니다. 닫는 즉시 조용해지게
하려면 다음 중 하나를 쓰세요.

- ninge를 `--focus-pause`로 실행합니다. 다른 탭으로 옮겨 갈 때도 일시정지합니다.
- Ghostty 설정에 `undo-timeout = 0`을 넣습니다. ninge는 즉시 종료되지만 모든 탭에서 되돌리기가
  꺼집니다.
- 다른 탭의 되돌리기는 살리고 ninge만 별도 Ghostty 인스턴스에서 실행합니다:
  `open -na Ghostty.app --args --undo-timeout=0 -e "$(command -v ninge)" /path/to/program.nds`

`Esc`를 두 번 누르면 프로그램을 끝내고 시작 화면으로 돌아가고, `Ctrl-C`나 `Ctrl-Q`를 누르면
ninge를 종료합니다. 어느 쪽이든 세이브를 먼저 저장합니다. ninge로는 직접 빌드한 홈브루처럼 실행할 권리가 있는
프로그램을 실행합니다. ninge는 ROM을 포함하지 않으며 BIOS나 펌웨어 파일도 필요하지 않습니다.

| 본체 | 키보드 | 게임패드 |
|---|---|---|
| 십자 키 | 방향키 | 십자 키 또는 왼쪽 스틱 |
| A, B | `X`, `Z` | 오른쪽, 아래쪽 버튼(표기가 아니라 위치 기준) |
| X, Y | `S`, `A` | 위쪽, 왼쪽 버튼 |
| L, R | `Q`, `W` | 숄더 버튼 |
| Start, Select | Enter, Backspace | Start, Select |
| 음량(ninge 기능) | `-` 작게, `=` 크게, 한 번에 5% | |
| 터치스크린 | 마우스: 왼쪽 버튼이 펜입니다. 또는 `Tab`으로 커서를 켜서 `h` `j` `k` `l`로 옮기고, Space로 누르고, `d`로 드래그를 켜고 끕니다 | |
| 마이크 | `M`을 누르고 있는 동안 마이크에 바람을 붑니다 | |
| 덮개 | `` ` ``로 닫고 엽니다 | |
| 게임 속도 | `[` 느리게, `]` 빠르게: 0.5배~4배. `\`는 보통 속도로 돌아가고, 다시 누르면 마지막 속도로 갑니다 | |
| 시작 화면으로 나가기 | `Esc`를 약 3초 안에 두 번 | |

위 표는 기본값입니다. 바꾸려면 ROM 없이 `ninge`를 실행하고 **Controls**에서 Enter를 누릅니다.
마이크, 덮개, 게임 속도를 포함해 각 항목의 키와 게임패드 버튼을 따로 정할 수 있습니다. 설정은
`~/Library/Application Support`(macOS)나 `~/.config`(Linux)의 `ninge/controls.conf`에
`key.a = X`, `pad.a = East` 같은 줄로 저장되고, 이후 모든 실행에 적용됩니다.

속도를 바꾸면 소리도 그만큼 빠르거나 느리게 재생되어 음높이가 달라집니다. 컴퓨터가 정한 속도를 못
따라가면 낼 수 있는 만큼만 빨라지며, 실제 속도는 패널에 나옵니다. 보통보다 빠르게 실행하는 동안에는
온라인 서비스의 연결이 시간 초과로 끊길 수 있습니다.

카트리지의 세이브는 ROM 옆에 확장자가 `.sav`인 파일로 저장됩니다. `--save PATH`로 다른 파일을
지정하고, 세이브 칩 자동 감지가 틀릴 때는 `--save-type TYPE`으로 칩을 지정합니다.

## 빌드와 테스트

```sh
./scripts/verify.sh            # 전체 게이트: 설정 검사, fmt, clippy, 테스트, 90% 커버리지
./scripts/build_testroms.sh    # 직접 만든 테스트 ROM을 testroms/build/에 빌드 (Docker 필요)
```

테스트 ROM은 [`testroms/`](testroms/)에 있는 베어메탈 프로그램입니다. digest로 고정한
Docker 이미지의 [BlocksDS](https://blocksds.skylyrac.net/) SDK로 빌드하므로 `verify.sh`에는
[Docker](https://www.docker.com/)가 필요합니다. `ninge-runner`는 화면 없이 ROM을 돌리고 각
화면의 해시를 출력합니다.

```sh
cargo run -p ninge-runner -- testroms/build/smoke.nds --frames 3
# frames=3 top=<hash> bottom=<hash>
```

## 브랜치와 릴리스

`develop`과 `main`은 풀 리퀘스트로만 바뀌고, CI가 통과해야 합니다.

```
<prefix>/<summary>  ──PR──▶  develop  ──release PR──▶  main  ──tag vX.Y.Z──▶  crates.io
```

`develop`에서 딴 브랜치는 제목이 접두어(`ADD:`, `FIX:`, `REF:`, `DEL:`, `DOCS:`, `UPT:`)로
시작하는 PR로 머지됩니다. 릴리스는 버전을 올리는 `develop` → `main` PR과, 그 뒤 `main`에 다는
`vX.Y.Z` 태그로 이뤄집니다. 태그가
[`release.yml`](.github/workflows/release.yml)을 실행하면 메인테이너의 승인 후
`ninge-core`와 `ninge`를 crates.io에 배포하고,
[`docs/release-notes/`](docs/release-notes/)의 노트로 GitHub Release를 만듭니다.
`ninge-runner`와 `ninge-tracediff`는 저장소용 도구라 배포하지 않습니다.

## 만드는 방법

ninge는 Claude Code로 작성합니다. 메인테이너가 목표와 설계 결정을 정하고 결과를 직접 써 보며, 코드와
테스트, 노트는 대부분 에이전트가 씁니다.

- **다른 에뮬레이터의 코드를 복사하거나 이식·번역하지 않습니다.** 코딩 에이전트는 GPL 에뮬레이터의
  소스를 열 수 없고, 잘 알려진 프로젝트는 훅이 막습니다. 사람은 문제를 어떻게 풀었는지 이해하려고 읽을 수 있습니다
  ([계획 §2](docs/PLAN-KO.md#2-법적라이선스-원칙-모든-작업에-우선-적용)). 참조 에뮬레이터의 릴리스
  바이너리는 비교용 블랙박스로만 쓸 수 있습니다.
- **이것을 클린룸 구현이라고 부르지 않습니다.** 언어 모델이 학습 데이터에서 에뮬레이터 소스를 보았을 수
  있고, 보지 않았다고 증명할 수 없습니다. 직접 확인할 수 있는 것은 저장소에 있습니다. 코드의 바탕이 된
  노트, 테스트, 커밋 기록입니다.
- **하드웨어 동작은 노트에서 구현합니다.** 주로 GBATEK을 바탕으로 우리 자신의 표현으로 쓴
  [`docs/hw/`](docs/hw/)의 노트입니다. 확실하지 않은 동작은 추측하지 않고 미확인(unverified)으로
  표시하며, 아직 많이 남아 있습니다.
- **실기에서 확인한 프로그램을 돌려 보았습니다.** ninge 자체를 실기와 나란히 비교한 적은 없습니다.
  [cleancart.nds](https://github.com/devgyurak/cleancart.nds)의 자가 판정 ROM은 DS Lite에서 실행해 본 것이고, 기대값은 대부분 GBATEK에서,
  일부는 그 실기에서 잰 값입니다. 이 ROM들을 ninge에서 돌려 찾은 차이를 #368~#385에서 반영했습니다.
  아직 자동 테스트에는 들어 있지 않습니다.
- **자동 테스트**는 직접 만든 것과, ARMv4T 명령을 확인하는
  [SingleStepTests](https://github.com/SingleStepTests/ARM7TDMI)의 ARM7TDMI 테스트입니다.
- 상용 ROM, 세이브, BIOS나 펌웨어 덤프, 또는 거기서 추출한 어떤 것도 이 저장소에 없습니다.
  직접 만든 테스트 ROM의 빌드 결과물조차 넣지 않습니다. 테스트는
  [`testroms/`](testroms/)에서 빌드한 프로그램과 위의 CPU 테스트만 씁니다.

전체 규칙은 [`AGENTS.md`](AGENTS.md) §3에 있습니다.

## 저장소 구조

```
crates/core/       ninge-core       에뮬레이터: 순수 로직, IO 없음
crates/frontend/   ninge            TUI와 `ninge` 바이너리
crates/runner/     ninge-runner     헤드리스 러너: 테스트, 트레이스, 골든 프레임
crates/tracediff/  ninge-tracediff  참조 에뮬레이터와의 트레이스 비교
testroms/          직접 만든 베어메탈 테스트 ROM 소스
tests/             통합 테스트, 골든 프레임 해시
docs/hw/           자체 표현으로 쓴 하드웨어 노트
docs/              계획, 현재 상태, 릴리스 노트, 로고
scripts/           verify.sh, 테스트 ROM 빌드, 에이전트 훅
AGENTS.md          모든 코딩 에이전트와 기여자를 위한 프로젝트 규칙
```

## 문서

| 문서 | 내용 |
|---|---|
| [`docs/PLAN-KO.md`](docs/PLAN-KO.md) ([English](docs/PLAN.md)) | 목표, 아키텍처, 단계별 로드맵([§5](docs/PLAN-KO.md#5-로드맵)), 레퍼런스([§9](docs/PLAN-KO.md#9-레퍼런스)) |
| [`docs/STATUS.md`](docs/STATUS.md) | 현재 단계, 단계별 완료 조건, 확정된 결정 |
| [`docs/release-notes/`](docs/release-notes/) | 릴리스마다 되는 것과 안 되는 것 |
| [`docs/hw/`](docs/hw/README.md) | 자체 표현으로 쓴 하드웨어 노트: 코드의 바탕 |
| [`AGENTS.md`](AGENTS.md) | 아키텍처 규칙([§2](AGENTS.md#2-architecture--never-violate)), 출처와 법적 규칙([§3](AGENTS.md#3-clean-room-and-legal-invariants--the-most-dangerous-part)), 테스트([§5](AGENTS.md#5-tests--enforced-rules)) |
| [`testroms/README.md`](testroms/README.md) | 테스트 ROM 각각과 그것이 확인하는 것 |
| [`tests/golden/README.md`](tests/golden/README.md) | 골든 프레임 해시를 만드는 법과 바꿀 수 있는 때 |
| [`decision` 라벨 이슈](https://github.com/devgyurak/ninge/issues?q=label%3Adecision) | 맥락과 대안을 함께 남긴 설계 결정 |

## 기여

먼저 [`AGENTS.md`](AGENTS.md)를 읽어 주세요. 아키텍처 규칙, 출처와 법적 규칙, 테스트 규칙이 모두
여기에 있고, 풀 리퀘스트 전에 `./scripts/verify.sh`가 통과해야 합니다. 풀 리퀘스트는
`develop`으로 보냅니다.

## 라이선스

[Apache License 2.0](LICENSE).

ninge는 Nintendo와 제휴하지 않았으며, Nintendo의 보증이나 후원을 받지 않습니다. Nintendo DS는
Nintendo의 상표이며, 여기서는 ninge가 어떤 하드웨어와 호환되는지 밝히는 데에만 씁니다.
