// 모든 테스트 파일보다 먼저 실행된다.
// `toBeInTheDocument()` 같은 DOM 전용 검증 함수를 쓸 수 있게 하고,
// 테스트가 끝날 때마다 화면을 비워 테스트끼리 영향을 주지 않게 한다.
import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(cleanup);
