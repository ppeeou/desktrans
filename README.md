# desktrans

회의나 영상에서 들리는 영어를 실시간으로 한국어 자막으로 보여주고, 끝나면 회의록과 요약을 남기는 데스크톱 앱입니다. macOS와 Windows에서 동작합니다.

- **실시간 자막** — PC에서 나오는 소리와 마이크를 받아써서, 영어는 한국어로 번역해 항상 위에 떠 있는 자막 창에 보여줍니다.
- **회의록과 요약** — 번역을 끄면 그동안의 내용이 폴더 하나에 `회의록.md`와 `요약.md`로 저장됩니다. 폴더 이름은 회의 내용에 맞게 붙습니다 (예: `2026-12-17_1432_출시 일정 회의`).
- **음성 인식은 내 PC에서** — Whisper 모델을 기기에서 실행합니다. 소리가 밖으로 나가지 않습니다.
- **번역·요약 모델 선택** — Claude 또는 이 PC의 Ollama 중에서, 번역용과 요약용을 따로 고릅니다.
- **앱 안에서 업데이트** — 새 버전이 나오면 앱이 알려주고 바로 설치합니다.

## 설치

[Releases](../../releases)에서 운영체제에 맞는 파일을 받습니다.

| 운영체제 | 파일 |
|---|---|
| Mac (Apple Silicon) | `desktrans_x.y.z_aarch64.dmg` |
| Mac (Intel) | `desktrans_x.y.z_x64.dmg` |
| Windows | `desktrans_x.y.z_x64-setup.exe` |

이 앱은 Apple·Microsoft의 개발자 서명 없이 배포되므로 처음 실행할 때 경고가 뜹니다.

- **Mac**: 앱을 응용 프로그램 폴더로 옮긴 뒤 한 번 실행하면 "열 수 없습니다"라는 경고가 뜹니다. **시스템 설정 → 개인정보 보호 및 보안**에서 아래쪽의 **그래도 열기**를 누르세요. 또는 터미널에서 `xattr -cr /Applications/desktrans.app`을 실행합니다.
- **Windows**: "Windows의 PC 보호" 창에서 **추가 정보 → 실행**을 누릅니다.

macOS는 14.6 이상이 필요합니다.

## 사용법

1. 앱을 켜면 화면에 반투명한 자막 창이 뜹니다. 끌어서 옮길 수 있습니다.
2. 트레이(메뉴 막대) 아이콘 → **설정**에서 번역·요약에 쓸 모델을 고릅니다.
   - **Claude**를 쓰려면 [Claude Console](https://platform.claude.com/)에서 만든 API 키를 입력합니다. 키는 이 PC의 보안 저장소(키체인)에만 보관됩니다.
   - **Ollama**를 쓰려면 [Ollama](https://ollama.com/)를 설치하고 모델을 하나 받아 둡니다.
3. 설정의 **입력 확인**으로 소리가 잡히는지 볼 수 있습니다. 처음에는 macOS가 마이크와 시스템 오디오 권한을 묻습니다.
4. 자막 창의 **켜기**를 누르면 번역이 시작됩니다. 처음 한 번은 음성 인식 모델(약 570MB)을 내려받습니다.
5. **끄기**를 누르면 회의록이 정리되고 요약 창이 뜹니다. 파일은 `문서/desktrans` 아래에 저장됩니다(설정에서 변경 가능).

### 알아둘 점

- 번역은 Whisper가 영어로 판단한 말에만 적용됩니다. 한국어로 한 말은 그대로 회의록에 남습니다.
- 회의록에서 **상대**는 PC에서 나온 소리, **나**는 마이크입니다.
- 스피커로 소리를 틀면 마이크가 그 소리를 다시 잡아 같은 말이 두 번 기록될 수 있습니다. 이어폰을 쓰거나 설정에서 마이크를 끄세요.
- Mac에서 소리 출력 장치가 마이크가 함께 달린 장치(일부 USB 헤드셋)이면 시스템 오디오를 캡처할 수 없습니다. 출력을 다른 장치로 바꾸세요.
- 요약의 정확도는 고른 모델에 달려 있습니다. 작은 로컬 모델은 회의록에 없는 내용을 지어내기도 하므로, 중요한 내용은 `회의록.md`와 대조해 보세요.
- 앱을 업데이트하면 macOS가 마이크·오디오 권한을 다시 물어볼 수 있습니다(서명 없이 배포하기 때문입니다).

## 개발

### 준비

도구 버전은 [mise.toml](mise.toml)에 적혀 있습니다. [mise](https://mise.jdx.dev/)가 있으면 한 번에 설치됩니다.

```sh
mise install          # Node, pnpm, Rust, cmake
pnpm install
```

Windows에서는 [Tauri의 준비 사항](https://tauri.app/start/prerequisites/)(Visual Studio C++ 빌드 도구, WebView2)도 필요합니다.

### 실행과 검사

```sh
pnpm tauri dev        # 앱 실행 (코드를 고치면 다시 불러옴)

pnpm test             # 프런트엔드 테스트
cargo test --workspace  # Rust 테스트
pnpm lint             # ESLint + Prettier
cargo clippy --workspace --all-targets -- -D warnings
```

배포용 앱을 내 PC에서 직접 만들어 보려면 `pnpm tauri build --bundles app`을 실행합니다. 결과는 `target/release/bundle` 아래에 생깁니다.

장치나 모델이 필요한 테스트는 평소에는 건너뜁니다. 직접 돌리려면:

```sh
# 실제 스피커/마이크 캡처
cargo test -p desktrans hardware_tests -- --ignored --nocapture

# 실제 Whisper 모델 (모델 파일과 16kHz 모노 영어 음성 WAV를 준비)
DESKTRANS_TEST_MODEL=ggml-base.bin DESKTRANS_TEST_WAV=hello.wav \
  cargo test -p desktrans model_tests -- --ignored --nocapture
```

### 손대지 않고 회의 하나 재현하기

WAV 파일을 소리 입력으로 쓰고, 켜고 끄는 것까지 자동으로 하게 할 수 있습니다. 마이크나 스피커 없이 자막·회의록·요약까지 전체 흐름을 확인할 때 씁니다.

```sh
pnpm tauri dev -- -- --input-wav meeting.wav --listen --stop-after 40
```

- `--input-wav <파일>`: 장치 대신 이 파일을 재생 속도에 맞춰 흘려 넣습니다.
- `--listen`: 실행하자마자 번역을 켭니다.
- `--stop-after <초>`: 그 시간 뒤에 번역을 끕니다(요약까지 진행).

Mac에서는 테스트용 음성을 이렇게 만들 수 있습니다.

```sh
say -o meeting.wav --data-format=LEI16@16000 "Good morning everyone. Let's get started."
```

### 코드 구조

판단이 들어가는 로직은 모두 `crates/core`에 있고, 하드웨어·네트워크·파일·화면에 닿는 코드는 얇은 어댑터로 분리되어 있습니다. 그래서 core의 테스트는 장치나 모델, 인터넷 없이 돕니다.

```
crates/core/          순수 로직 (Tauri·오디오 장치·Whisper에 의존하지 않음)
  ports.rs            외부 세계에 기대하는 것(trait): 오디오 소스, 받아쓰기, 언어 모델, 시계, 저장소
  audio/              16kHz 모노 변환, 입력 레벨
  speech_detector.rs  말소리 감지
  segmenter.rs        소리를 발화 단위로 자르기
  pipeline.rs         실시간 받아쓰기
  translate.rs        번역 요청 만들기, 번역 대기열
  interpreter.rs      받아쓰기 + 번역
  meeting.rs          회의 한 번의 시작부터 마무리까지
  summarize.rs        요약 요청과 결과 해석
  transcript_md.rs    회의록·요약 마크다운
  folder_name.rs      회의 폴더 이름
  llm/                Claude·Ollama의 요청/응답 형식
  testing/            테스트용 가짜 구현
src-tauri/            앱 껍데기와 어댑터
  adapters/           cpal(오디오), Whisper, Claude, Ollama, 파일, 키체인
  listening.rs        켜기/끄기 절차
  listening_switch.rs 켜짐/꺼짐 상태 전이
  updater.rs          업데이트 확인과 설치
src/                  화면 (React)
  overlay/            자막 창
  settings/           설정 창
  summary/            요약 창
  state/              이벤트 → 화면 상태 (순수 함수)
  lib/ipc.ts          Rust와의 통신을 모아 둔 곳
```

## 배포

### 처음 한 번

1. GitHub에 **public** 저장소를 만들고 코드를 올립니다. (앱이 로그인 없이 Releases를 읽어야 하므로 public이어야 합니다.)
2. 업데이트 파일에 서명할 키를 만듭니다. **개인키를 잃어버리면 이미 설치된 앱에 업데이트를 보낼 수 없으니 잘 보관하세요.**
   ```sh
   pnpm tauri signer generate -w ~/.tauri/desktrans.key
   ```
3. [src-tauri/tauri.conf.json](src-tauri/tauri.conf.json)의 `plugins.updater`를 채웁니다.
   - `pubkey`: 방금 만들어진 `~/.tauri/desktrans.key.pub` 파일의 내용
   - `endpoints`: `OWNER/REPO`를 실제 저장소 이름으로
4. 저장소의 **Settings → Secrets and variables → Actions**에 secret을 등록합니다.
   - `TAURI_SIGNING_PRIVATE_KEY`: `~/.tauri/desktrans.key` 파일의 내용
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: 키를 만들 때 정한 암호

### 새 버전 내기

1. [src-tauri/Cargo.toml](src-tauri/Cargo.toml)의 `version`을 올립니다.
2. 같은 버전의 태그를 만들어 푸시합니다.
   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```
3. [릴리스 워크플로](.github/workflows/release.yml)가 테스트를 돌린 뒤 Mac·Windows용 설치 파일을 만들어 Release에 올립니다. 설치된 앱은 다음에 켤 때, 또는 트레이의 **업데이트 확인**을 누를 때 새 버전을 알려줍니다.
