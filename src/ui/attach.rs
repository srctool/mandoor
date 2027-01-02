//! Files and images added to the prompt. Copies are made at once, so later
//! changes to the original cannot alter what was reviewed.
use super::*;
use mandoor::attachments::{self, Attachment, MAX_COUNT};
use std::path::PathBuf;

enum Source {
    File(PathBuf),
    Image(Vec<u8>, &'static str),
}

/// Copied files win over their text form. Text wins over a preview image that
/// some apps add beside it.
fn sources(item: &ClipboardItem) -> Vec<Source> {
    let files: Vec<_> = item
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(files) => Some(files.paths()),
            _ => None,
        })
        .flatten()
        .map(|file| Source::File(file.clone()))
        .collect();
    if !files.is_empty() || item.text().is_some_and(|text| !text.trim().is_empty()) {
        return files;
    }
    item.entries()
        .iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::Image(image) => {
                let kind = match image.format {
                    ImageFormat::Png => "png",
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Gif => "gif",
                    ImageFormat::Svg => "svg",
                    ImageFormat::Bmp => "bmp",
                    ImageFormat::Tiff => "tiff",
                    ImageFormat::Ico => "ico",
                    ImageFormat::Pnm => "pnm",
                };
                Some(Source::Image(image.bytes.clone(), kind))
            }
            _ => None,
        })
        .collect()
}
fn previewed(name: &str) -> bool {
    let kind = name.rsplit('.').next().unwrap_or_default().to_lowercase();
    matches!(
        kind.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff"
    )
}

impl Ui {
    /// Returns whether the clipboard held something to attach.
    pub(super) fn paste(&mut self, item: &ClipboardItem, cx: &mut Ctx) -> bool {
        let found = sources(item);
        let attach = !found.is_empty();
        if attach
            && self
                .steering
                .as_ref()
                .is_some_and(|s| s.follow_up.is_some())
        {
            self.error = Some(
                "Follow-ups accept project references only. Use @ to choose a text file.".into(),
            );
            cx.notify();
        } else if attach {
            self.attach(found, cx);
        }
        attach
    }
    fn attach(&mut self, found: Vec<Source>, cx: &mut Ctx) {
        let paths = self.paths.clone();
        let epoch = self.attachment_epoch;
        self.pending_attachments += 1;
        cx.spawn(async move |this, cx| {
            let stored = cx
                .background_spawn(async move {
                    found
                        .into_iter()
                        .take(MAX_COUNT + 1)
                        .map(|source| match source {
                            Source::File(file) => attachments::import(&paths, &file),
                            Source::Image(bytes, kind) => {
                                attachments::store(&paths, &format!("Pasted image.{kind}"), &bytes)
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |ui, cx| {
                // The prompt may be gone by the time a large file is copied.
                if ui.attachment_epoch != epoch {
                    return;
                }
                ui.pending_attachments -= 1;
                for item in stored {
                    match item {
                        Ok(item) if ui.attachments.iter().any(|a| a.sha256 == item.sha256) => {}
                        Ok(_) if ui.attachments.len() >= MAX_COUNT => {
                            ui.error = Some(format!("Attach up to {MAX_COUNT} files"))
                        }
                        Ok(item) => ui.attachments.push(item),
                        Err(err) => ui.error = Some(format!("{err:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn thumbnail(&self, item: &Attachment, size: f32) -> Option<Img> {
        previewed(&item.name).then(|| {
            img(item.path(&self.paths))
                .size(px(size))
                .rounded_md()
                .object_fit(ObjectFit::Cover)
        })
    }
    /// The button and removable items below the prompt.
    pub(super) fn attachment_row(&self, cx: &Ctx) -> Div {
        let mut list =
            row()
                .flex_wrap()
                .child(button("attach-file", "Attach file", false, cx, |ui, cx| {
                    let epoch = ui.attachment_epoch;
                    let request = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: true,
                        prompt: Some("Attach".into()),
                    });
                    cx.spawn(async move |this, cx| {
                        let result = request.await;
                        let _ = this.update(cx, |ui, cx| match result {
                            _ if ui.attachment_epoch != epoch => {}
                            Ok(Ok(Some(files))) => {
                                ui.attach(files.into_iter().map(Source::File).collect(), cx)
                            }
                            Ok(Err(err)) => {
                                ui.error = Some(format!("{err:#}"));
                                cx.notify();
                            }
                            _ => {}
                        });
                    })
                    .detach();
                }));
        if self.pending_attachments > 0 {
            list = list.child(hint("Copying attachments…", cx));
        } else if self.attachments.is_empty() {
            return list.child(hint(
                "Or paste an image or copied files into the message",
                cx,
            ));
        }
        for item in &self.attachments {
            let key = item.sha256.clone();
            list = list.child(
                control(
                    format!("attachment-{key}"),
                    format!("Remove attachment {}", item.name),
                    cx,
                )
                .px_2()
                .h(px(29.))
                .gap_2()
                .rounded_md()
                .text_size(px(12.))
                .bg(cx.theme().secondary)
                .children(self.thumbnail(item, 21.))
                .child(item.label())
                .child("×")
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.attachments.retain(|a| a.sha256 != key);
                    cx.notify();
                })),
            );
        }
        list
    }
    /// Read-only list for the review and the task.
    pub(super) fn attached(&self, items: &[Attachment], cx: &Ctx) -> Option<Div> {
        (!items.is_empty()).then(|| {
            let mut list = row().flex_wrap().child(hint("Attachments", cx));
            for item in items {
                list = list
                    .children(self.thumbnail(item, 48.))
                    .child(hint(item.label(), cx));
            }
            list
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Source, sources};
    use gpui::{ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Image, ImageFormat};

    #[test]
    fn only_images_and_copied_files_replace_a_text_paste() {
        let image = || ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]));
        let text = |s: &str| ClipboardEntry::String(ClipboardString::new(s.into()));
        let files = ClipboardEntry::ExternalPaths(ExternalPaths(
            vec!["/tmp/a.md".into(), "/tmp/b.md".into()].into(),
        ));
        let found = |entries| sources(&ClipboardItem { entries });
        assert!(found(vec![text("plain words")]).is_empty());
        assert!(found(vec![text("cells"), image()]).is_empty());
        assert!(matches!(
            found(vec![image()])[..],
            [Source::Image(_, "png")]
        ));
        assert!(matches!(
            found(vec![text("a.md b.md"), files])[..],
            [Source::File(_), Source::File(_)]
        ));
    }
}
