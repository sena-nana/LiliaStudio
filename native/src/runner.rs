//! AI 任务的工作线程：任务按提交顺序逐个执行，界面线程只收到变化通知。

use std::{
    sync::{
        mpsc::{channel, Sender},
        Arc,
    },
    thread,
};

use ameya_core::studio::Studio;

pub struct JobRunner {
    queue: Sender<String>,
}

impl JobRunner {
    pub fn start(studio: Arc<Studio>, changed: impl Fn() + Send + 'static) -> Result<Self, String> {
        let (queue, jobs) = channel::<String>();
        thread::Builder::new()
            .name("ameya-jobs".into())
            .spawn(move || {
                for job in jobs {
                    // 失败原因由任务记录本身保存，界面从记录读取。
                    let _ = studio.run_job(&job);
                    changed();
                }
            })
            .map_err(|error| format!("无法启动任务线程：{error}"))?;
        Ok(Self { queue })
    }

    pub fn run(&self, job_id: String) -> Result<(), String> {
        self.queue
            .send(job_id)
            .map_err(|_| "任务线程已停止，请重启应用".into())
    }
}
