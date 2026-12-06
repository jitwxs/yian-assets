use rust_i18n::t;
use std::{cell::Cell, collections::BTreeMap, ops::Range, path::PathBuf, rc::Rc, sync::Arc};

use chrono::Local;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::Notification,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    RenderImage, Styled as _, Subscription, Task, TestSupportExt as _, UniformListScrollHandle,
    Window, div, img, prelude::FluentBuilder as _, px, uniform_list,
};
use hayro::{
    PixmapSettings, RenderCache,
    hayro_syntax::{Pdf, page::Page},
};
use image::{Frame, RgbaImage};

use crate::data_flow::{dirs_home, file_name};

type PageImage = Result<Arc<RenderImage>, String>;

/// 预览和保存共用同一份 PDF。只保留可见页面与相邻页面的位图。
pub(crate) struct StatementPreview {
    pdf: Option<Arc<Pdf>>,
    images: BTreeMap<usize, PageImage>,
    error: Option<String>,
    scroll: UniformListScrollHandle,
    requested: Range<usize>,
    suggested_name: String,
    saving: bool,
    _render_task: Option<Task<()>>,
    _release: Subscription,
}

impl StatementPreview {
    pub(crate) fn new(
        statement: Result<statement::Statement, String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (render_task, error) = match statement {
            Ok(statement) => (
                Some(cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_spawn(async move {
                            let fonts = statement::Fonts::system()?;
                            let pdf =
                                Pdf::new(statement::pdf(&statement, &fonts)?).map_err(|error| {
                                    t!("statement.read_failed", error = format!("{error:?}"))
                                        .to_string()
                                })?;
                            let first_page = pdf
                                .pages()
                                .first()
                                .ok_or_else(|| t!("statement.no_pages").to_string())?;
                            let image = render_page(first_page, &RenderCache::new())?;
                            Ok::<_, String>((Arc::new(pdf), image))
                        })
                        .await;
                    this.update(cx, |preview, cx| {
                        match result {
                            Ok((pdf, image)) => {
                                preview.pdf = Some(pdf);
                                preview.images.insert(0, Ok(image));
                            }
                            Err(error) => preview.error = Some(error),
                        }
                        cx.notify();
                    })
                    .ok();
                })),
                None,
            ),
            Err(error) => (None, Some(error)),
        };
        Self {
            pdf: None,
            images: BTreeMap::new(),
            error,
            scroll: UniformListScrollHandle::new(),
            requested: 0..0,
            suggested_name: format!("yian-statement-{}.pdf", Local::now().format("%Y%m%d")),
            saving: false,
            _render_task: render_task,
            _release: cx.on_release(|preview, cx| {
                for image in std::mem::take(&mut preview.images).into_values().flatten() {
                    cx.drop_image(image, None);
                }
            }),
        }
    }

    fn load_visible(&mut self, visible: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf) = self.pdf.clone() else { return };
        let requested = visible.start.saturating_sub(1)..(visible.end + 1).min(pdf.pages().len());
        if self.requested == requested {
            return;
        }
        self.requested = requested.clone();
        self.images.retain(|index, image| {
            if requested.contains(index) {
                return true;
            }
            if let Ok(image) = image {
                let _ = window.drop_image(image.clone());
            }
            false
        });
        let missing: Vec<_> = requested
            .filter(|index| !self.images.contains_key(index))
            .collect();
        self._render_task = (!missing.is_empty()).then(|| {
            cx.spawn(async move |this, cx| {
                let rendered = cx
                    .background_spawn(async move {
                        let cache = RenderCache::new();
                        missing
                            .into_iter()
                            .map(|index| (index, render_page(&pdf.pages()[index], &cache)))
                            .collect::<Vec<_>>()
                    })
                    .await;
                this.update(cx, |preview, cx| {
                    preview.images.extend(rendered);
                    cx.notify();
                })
                .ok();
            })
        });
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf) = self.pdf.clone().filter(|_| !self.saving) else {
            return;
        };
        self.saving = true;
        cx.notify();
        let directory = dirs_home().unwrap_or_else(|| PathBuf::from("."));
        let chosen = cx.prompt_for_new_path(&directory, Some(&self.suggested_name));
        cx.spawn_in(window, async move |this, cx| {
            let result = match chosen.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move {
                        std::fs::write(&path, pdf.data())
                            .map(|()| Some(path))
                            .map_err(|error| error.to_string())
                    })
                    .await
                }
                Ok(Err(error)) => Err(error.to_string()),
                Ok(Ok(None)) | Err(_) => Ok(None),
            };
            this.update_in(cx, |preview, window, cx| {
                preview.saving = false;
                match result {
                    Ok(Some(path)) => window.push_notification(
                        Notification::success(t!("statement.saved", file = file_name(&path))),
                        cx,
                    ),
                    Err(error) => window.push_notification(
                        Notification::error(t!("statement.save_failed", error = error)),
                        cx,
                    ),
                    Ok(None) => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for StatementPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let document = v_flex()
            .id("statement-preview-document")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.muted);
        let document = if let Some(pdf) = &self.pdf {
            let preview = cx.weak_entity();
            // 同一帧先测量行高，再请求实际可见范围，只加载最后一次请求。
            let pending = Rc::new(Cell::new(None));
            let pages = uniform_list(
                "statement-pages",
                pdf.pages().len(),
                move |range, window, cx| {
                    if pending.replace(Some(range.clone())).is_none() {
                        let pending = pending.clone();
                        let preview = preview.clone();
                        window.defer(cx, move |window, cx| {
                            if let Some(visible) = pending.take() {
                                preview
                                    .update(cx, |preview, cx| {
                                        preview.load_visible(visible, window, cx)
                                    })
                                    .ok();
                            }
                        });
                    }
                    let Some(preview) = preview.upgrade() else {
                        return Vec::new();
                    };
                    let preview = preview.read(cx);
                    range
                        .map(|index| {
                            let tile = v_flex()
                                .h(px(842.))
                                .w(px(595.))
                                .items_center()
                                .justify_center();
                            let page = match preview.images.get(&index) {
                                Some(Ok(image)) => tile.child(
                                    div()
                                        .id(("statement-preview-page", index))
                                        .test_support()
                                        .size_full()
                                        .child(img(image.clone()).size_full()),
                                ),
                                Some(Err(error)) => tile.child(error.clone()),
                                None => tile.child(Spinner::new().small()),
                            };
                            v_flex()
                                .w_full()
                                .h(px(842.) + gpui_kit::rems(1.).to_pixels(window.rem_size()))
                                .items_center()
                                .justify_center()
                                .child(page.bg(cx.theme().background))
                        })
                        .collect()
                },
            )
            .size_full()
            .track_scroll(&self.scroll);
            document.child(pages).vertical_scrollbar(&self.scroll)
        } else {
            document.justify_center().items_center().p_6().child(
                h_flex()
                    .gap_2()
                    .text_color(theme.muted_foreground)
                    .when_some(self.error.as_ref(), |row, error| row.child(error.clone()))
                    .when(self.error.is_none(), |row| {
                        row.child(Spinner::new().small())
                            .child(t!("statement.generating"))
                    }),
            )
        };

        v_flex()
            .size_full()
            .min_h_0()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .p_4()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_lg()
                            .font_medium()
                            .child(t!("statement.preview_title")),
                    )
                    .child(
                        Button::new("statement-save-pdf")
                            .primary()
                            .tab_stop(true)
                            .label(if self.saving {
                                t!("statement.saving")
                            } else {
                                t!("statement.save_pdf")
                            })
                            .disabled(self.pdf.is_none() || self.saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
            .child(document)
    }
}

fn render_page<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
) -> Result<Arc<RenderImage>, String> {
    let pixmap = hayro::render(
        page,
        cache,
        &Default::default(),
        &Default::default(),
        &PixmapSettings {
            x_scale: 2.,
            y_scale: 2.,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    let mut image = RgbaImage::from_raw(
        pixmap.width().into(),
        pixmap.height().into(),
        pixmap.data_as_u8_slice().to_vec(),
    )
    .ok_or_else(|| t!("statement.render_failed").to_string())?;
    // GPUI expects BGRA. The white paper background makes the pixels opaque.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([Frame::new(image)])))
}
