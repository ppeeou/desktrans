use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::ports::{Llm, LlmError, LlmRequest};

/// 미리 정해 둔 답을 차례로 내놓는 가짜 언어 모델.
///
/// 진짜 모델처럼 답을 두 조각으로 나눠 흘려준다. 받은 요청은 모두 기록해 두므로,
/// 테스트는 "모델에게 무엇을 물었는지"를 확인할 수 있다.
/// 정해 둔 답을 다 쓰고도 더 부르면 패닉한다.
pub struct FakeLlm {
    replies: Mutex<VecDeque<Result<String, LlmError>>>,
    requests: Arc<Mutex<Vec<LlmRequest>>>,
}

impl FakeLlm {
    /// 부를 때마다 `replies`를 차례로 답한다.
    pub fn replying(replies: &[&str]) -> Self {
        Self::returning(replies.iter().map(|reply| Ok(reply.to_string())).collect())
    }

    /// 부를 때마다 `results`를 차례로 돌려준다. 실패를 섞을 때 쓴다.
    pub fn returning(results: Vec<Result<String, LlmError>>) -> Self {
        Self {
            replies: Mutex::new(results.into()),
            requests: Arc::default(),
        }
    }

    /// 받은 요청들의 기록. 가짜를 다른 곳에 넘긴 뒤에도 볼 수 있도록 미리 받아 둔다.
    pub fn requests(&self) -> Arc<Mutex<Vec<LlmRequest>>> {
        Arc::clone(&self.requests)
    }
}

impl Llm for FakeLlm {
    fn complete(
        &self,
        request: &LlmRequest,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<String, LlmError> {
        self.requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(request.clone());
        let reply = self
            .replies
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front()
            .expect("FakeLlm에 정해 둔 답보다 많은 요청이 들어왔다")?;

        let middle = reply
            .char_indices()
            .nth(reply.chars().count() / 2)
            .map_or(0, |(index, _)| index);
        let (first_half, second_half) = reply.split_at(middle);
        for piece in [first_half, second_half] {
            if !piece.is_empty() {
                on_text(piece);
            }
        }
        Ok(reply)
    }
}
