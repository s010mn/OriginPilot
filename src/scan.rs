//! 纯离线 PNG 批量检查。仅工作线程持有图像，结果按输入顺序写入。

use crate::{audit::inspect_png, types::Receipt};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::Instant,
};

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// 限制读取量，即使文件在打开后继续增长也不越界。
fn read_png(path: &Path) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("cannot open PNG: {e}"))?;
    let metadata = file
        .metadata()
        .map_err(|e| format!("cannot stat PNG: {e}"))?;
    if !metadata.is_file() {
        return Err("expected a regular PNG file".into());
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(format!("PNG exceeds {MAX_FILE_BYTES} byte limit"));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read PNG: {e}"))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("PNG exceeds {MAX_FILE_BYTES} byte limit"));
    }
    Ok(bytes)
}

/// 解码失败时保留已读入文件的指纹，不伪造像素测量值。
fn scan_file(path: &Path) -> Value {
    let mut row = json!({
        "file": path.to_string_lossy(), "status": "error", "error": null,
        "bytes": null, "sha256": null, "width": null, "height": null,
        "pixels": null, "ink": null, "margin": null,
    });
    let stats = read_png(path).and_then(|bytes| {
        row["bytes"] = json!(bytes.len());
        row["sha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
        inspect_png(&bytes)
    });
    match stats {
        Ok(stats) => {
            row["width"] = json!(stats.w);
            row["height"] = json!(stats.h);
            row["pixels"] = json!(stats.pixels());
            row["ink"] = json!(stats.ink);
            row["margin"] = json!(stats.margin);
            row["status"] = if stats.blank {
                json!("blank")
            } else if stats.sparse() || stats.margin.is_some_and(|m| m.contains(&0)) {
                json!("review")
            } else {
                json!("ok")
            };
        }
        Err(error) => row["error"] = json!(error),
    }
    row
}

/// 最多四个工作线程，锁仅用于分配下一个输入及其专属输出槽。
pub(crate) fn run(paths: Vec<PathBuf>) -> Receipt {
    let started = Instant::now();
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4)
        .min(paths.len());
    let mut files = vec![Value::Null; paths.len()];
    let jobs = Mutex::new(paths.iter().zip(&mut files));
    let work = || loop {
        let job = jobs.lock().unwrap().next();
        let Some((path, slot)) = job else { break };
        *slot = scan_file(path);
    };
    thread::scope(|scope| {
        for _ in 1..workers {
            scope.spawn(work);
        }
        work();
    });

    let count = |status: &str| files.iter().filter(|row| row["status"] == status).count();
    let blank = count("blank");
    let error = count("error");
    let mut result = json!({
        "total": files.len(),
        "counts": {
            "ok": count("ok"), "review": count("review"), "blank": blank, "error": error,
        },
    });
    result["files"] = Value::Array(files);
    let mut receipt = if blank + error > 0 {
        Receipt::err(
            Some("scan"),
            10,
            "scan_failed",
            "scan",
            format!("{blank} blank PNG(s), {error} file error(s)"),
            "inspect result.files for blank or unreadable images",
        )
    } else {
        Receipt::ok("scan", None)
    };
    receipt.result = Some(result);
    receipt.elapsed_ms = started.elapsed().as_millis() as u64;
    receipt
}

/// 常驻模式只接受路径数组。限制每行的读取量，坏请求不影响下一批。
pub(crate) fn serve() -> i32 {
    use std::io::{self, BufRead, Write};
    const MAX_LINE: u64 = 1024 * 1024;
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut buf)
        {
            Ok(0) => return 0,
            Ok(_) => (),
            Err(_) => return 11,
        }
        let paths = if buf.len() as u64 > MAX_LINE {
            if !buf.ends_with(b"\n") && input.skip_until(b'\n').is_err() {
                return 11;
            }
            None
        } else {
            serde_json::from_slice::<Vec<PathBuf>>(&buf).ok()
        };
        let response = match paths {
            Some(files)
                if (1..=4096).contains(&files.len())
                    && files.iter().all(|p| !p.as_os_str().is_empty()) =>
            {
                run(files)
            }
            _ => Receipt::err(
                Some("scan"),
                2,
                "usage",
                "args",
                "Invalid scan request",
                "Send one UTF-8 JSON array of 1 to 4096 nonempty PNG paths per line (up to 1 MiB).",
            ),
        };
        if serde_json::to_writer(&mut out, &response).is_err()
            || out.write_all(b"\n").and_then(|_| out.flush()).is_err()
        {
            return 11;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn encode(pixels: &[[u8; 4]; 51]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 17, 3);
        encoder.set_color(png::ColorType::Rgba);
        {
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(pixels.as_flattened()).unwrap();
        }
        bytes
    }

    #[test]
    fn retains_order_and_measurements_for_mixed_batch() {
        let dir = tempfile::tempdir().unwrap();
        let save = |name: &str, pixels| {
            let path = dir.path().join(name);
            fs::write(&path, encode(&pixels)).unwrap();
            path
        };
        let mut pixels = [[255; 4]; 51];
        let white = save("white.png", pixels);
        pixels[17 + 15] = [0, 0, 0, 255];
        let sparse = save("sparse.png", pixels);
        pixels[17 + 1] = [1, 2, 3, 128];
        let good = save("图.png", pixels);
        pixels[17 + 16] = [0, 0, 0, 255];
        let edge = save("edge.png", pixels);
        let gray = save("gray.png", [[127, 127, 127, 255]; 51]);
        let mut transparent = [[0; 4]; 51];
        transparent[50] = [255, 0, 1, 0];
        let clear = save("clear.png", transparent);
        let missing = dir.path().join("missing.png");
        let review = run(vec![sparse.clone(), edge.clone()]);
        assert!(review.ok);
        assert_eq!(review.result.unwrap()["counts"]["review"], 2);
        let paths = vec![
            good.clone(),
            sparse,
            edge,
            gray.clone(),
            clear,
            white,
            missing,
            good,
        ];
        let receipt = run(paths.clone());
        assert!(!receipt.ok);
        assert_eq!(receipt.exit_code, 10);
        let result = receipt.result.unwrap();
        assert_eq!(
            result["counts"],
            json!({"ok":2, "review":2, "blank":3, "error":1})
        );
        let files = &result["files"];
        for (i, path) in paths.iter().enumerate() {
            assert_eq!(files[i]["file"], json!(path));
        }
        assert_eq!(files[0], files[7]);
        assert_eq!(files[0]["margin"], json!([1, 1, 1, 1]));
        assert_eq!(files[0]["pixels"], 51);
        assert_eq!(files[1]["ink"], 1);
        assert_eq!(files[2]["margin"], json!([1, 1, 0, 1]));
        assert_eq!(files[3]["ink"], 51);
        assert_eq!(files[4]["ink"], 0);
        assert!(files[6]["error"].is_string());
        let audit =
            crate::audit::run_audit(&fs::read(gray).unwrap(), None, None, "diag1", 140.0, None)
                .unwrap();
        assert_eq!(audit.status, "fail");
        assert_eq!(audit.report.issues[0].code, "BLANK");
    }

    #[test]
    fn rejects_damaged_png_even_after_last_pixel() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.png");
        let mut bytes = encode(&[[255; 4]; 51]);
        for cut in [1, 12, bytes.len() / 2] {
            assert!(inspect_png(&bytes[..bytes.len() - cut]).is_err());
        }
        bytes.push(0);
        assert!(inspect_png(&bytes).is_err());
        bytes.pop();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&path, &bytes).unwrap();
        let receipt = run(vec![path]);
        assert_eq!(receipt.exit_code, 10);
        let row = &receipt.result.unwrap()["files"][0];
        assert_eq!(row["status"], "error");
        assert!(row["pixels"].is_null());
        assert_eq!(row["sha256"], format!("{:x}", Sha256::digest(&bytes)));
    }
}
