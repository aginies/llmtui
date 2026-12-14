use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Cell, Clear, Padding, Paragraph, Row, Table, Wrap},
};
use unicode_width::UnicodeWidthStr;

use super::App;
use super::onboarding;
use crate::backend::hardware::GpuVendor;
use crate::models::Backend;
use crate::tui::app::{ConfirmationKind, DirEntry, GlobalMode, ListPicker, ListPickerKind};
use crate::tui::colors::*;
use crate::tui::format_bench_params;
use crate::tui::format_context_k;
use crate::tui::panel;
use crate::tui::render_vertical_scrollbar;
use crate::tui::settings::profile_settings_parts;

fn center_rect(area: Rect, w: u16, h: u16) -> Rect {
    let x = if area.width > w {
        (area.width - w) / 2
    } else {
        0
    };
    let y = if area.height > h {
        (area.height - h) / 2
    } else {
        0
    };
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// A centered popup frame.
///
/// Centralizes the idiom every overlay used to repeat by hand: compute a
/// centered `Rect`, build the standard `Block` (title + borders + accent
/// style + padding), and expose the inner content area. Renderers build a
/// `Popup`, call [`Popup::render_frame`] to draw the border, then render
/// their content into [`Popup::inner`] (or attach [`Popup::block`] to a
/// widget that draws its own content).
struct Popup<'a> {
    area: Rect,
    block: Block<'a>,
}

impl<'a> Popup<'a> {
    /// Standard accent popup: fixed `w`×`h`, centered in `area`, rounded
    /// border, 1-cell padding. The title is used verbatim — wrap it in
    /// `Span::styled` for a colored/bold title.
    fn new(area: Rect, w: u16, h: u16, title: impl Into<Line<'a>>) -> Self {
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(ACCENT))
            .border_type(BorderType::Rounded)
            .padding(PADDING);
        Self {
            area: center_rect(area, w, h),
            block,
        }
    }

    /// Double-border variant with no padding (content goes into
    /// [`Popup::inner`], which here is just the area inside the border).
    fn double(area: Rect, w: u16, h: u16, title: impl Into<Line<'a>>) -> Self {
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(ACCENT))
            .border_type(BorderType::Double);
        Self {
            area: center_rect(area, w, h),
            block,
        }
    }

    /// Wrap an already-centered rect and a custom block (for renderers whose
    /// border style or title differs from the standard). The block's own
    /// padding is honored by [`Popup::inner`].
    fn from_parts(area: Rect, block: Block<'a>) -> Self {
        Self { area, block }
    }

    /// Draw the frame: clear the area, then render the bordered block.
    fn render_frame(&self, f: &mut Frame) {
        f.render_widget(Clear, self.area);
        f.render_widget(self.block.clone(), self.area);
    }

    /// The outer (centered) rect.
    fn area(&self) -> Rect {
        self.area
    }

    /// The inner content area, inside the border and padding.
    /// `Block::inner` already accounts for the block's own padding, so the
    /// popup must not subtract it again.
    fn inner(&self) -> Rect {
        self.block.inner(self.area)
    }
}

fn render_popup(
    f: &mut Frame,
    area: Rect,
    title: Span,
    lines: Vec<Line>,
    border_type: BorderType,
    wrap: bool,
) {
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .border_type(border_type)
        .padding(PADDING);
    let popup = Popup::from_parts(area, block);
    popup.render_frame(f);
    let mut paragraph = Paragraph::new(lines);
    if wrap {
        paragraph = paragraph.wrap(Wrap { trim: false });
    }
    f.render_widget(paragraph, popup.inner());
}

const PICKER_WIDTH: u16 = 80;
const PADDING: Padding = Padding {
    left: 1,
    right: 1,
    top: 1,
    bottom: 1,
};

fn picker_max_height(area: Rect) -> usize {
    ((area.height as f64 * 0.8).floor() as usize).max(10)
}

/// Compute the visible window for a scrollable picker list.
/// `blocks` are the full entry blocks (1-2 lines each), `chrome_lines` are
/// non-list lines (help block, preview block, footer block).
/// Returns (visible_blocks, scroll_offset, box_height).
fn picker_block_window(
    area: Rect,
    blocks: &[Vec<Line>],
    selected: usize,
    offset: &mut usize,
    chrome_lines: usize,
) -> (usize, usize, u16) {
    let max_h = picker_max_height(area);
    let visible_lines = max_h.saturating_sub(4 + chrome_lines);
    let total_lines: usize = blocks.iter().map(|b| b.len()).sum();
    if total_lines <= visible_lines {
        *offset = 0;
        return (
            blocks.len(),
            0,
            (total_lines + chrome_lines + 4).clamp(10, max_h) as u16,
        );
    }
    let total = blocks.len();
    let mut off = (*offset).min(total.saturating_sub(1));
    let mut fit = 0usize;
    let mut used = 0usize;
    for b in blocks.iter().skip(off) {
        if fit > 0 && used + b.len() > visible_lines {
            break;
        }
        fit += 1;
        used += b.len();
    }
    if fit == 0 {
        fit = 1;
    }
    if selected < off {
        off = selected;
    } else if selected >= off + fit {
        off = selected + 1 - fit;
    }
    *offset = off;
    (fit, off, max_h as u16)
}

fn render_picker_popup(
    f: &mut Frame,
    area: Rect,
    title: Span,
    help: Option<Line>,
    lines: Vec<Line>,
    footer: Option<Line>,
    scroll: Option<(usize, usize, usize)>,
) {
    render_picker_popup_w(f, area, PICKER_WIDTH, title, help, lines, footer, scroll);
}

/// Like [`render_picker_popup`] but with an explicit popup width (clamped to
/// the available area). Used by pickers whose rows are wider than the default.
#[allow(clippy::too_many_arguments)]
fn render_picker_popup_w(
    f: &mut Frame,
    area: Rect,
    width: u16,
    title: Span,
    help: Option<Line>,
    lines: Vec<Line>,
    footer: Option<Line>,
    scroll: Option<(usize, usize, usize)>,
) {
    let help_block = usize::from(help.is_some()) * 2;
    let footer_block = usize::from(footer.is_some()) * 2;
    let content = lines.len() + help_block + footer_block;
    let h = (content + 4).clamp(10, picker_max_height(area)) as u16;
    let w = width.min(area.width);
    let h = h.min(area.height);
    let popup = Popup::new(area, w, h, title);
    let picker_area = popup.area();
    let mut all_lines = Vec::new();
    if let Some(help) = help {
        all_lines.push(help);
        all_lines.push(Line::from(""));
    }
    all_lines.extend(lines);
    if let Some(footer) = footer {
        all_lines.push(Line::from(""));
        all_lines.push(footer);
    }
    popup.render_frame(f);
    f.render_widget(Paragraph::new(all_lines), popup.inner());
    if let Some((total, offset, visible)) = scroll
        && total > visible
    {
        render_vertical_scrollbar(
            f,
            picker_area,
            total,
            offset,
            (2 + help_block) as u16,
            (4 + help_block + footer_block) as u16,
        );
    }
}

/// Title for a generic list picker (single i18n key per kind).
fn list_picker_title(picker: &ListPicker) -> &'static str {
    match picker.kind {
        ListPickerKind::SpecType => crate::t!("dialog.spec.title"),
        ListPickerKind::TensorSplit => crate::t!("dialog.tensor_split.title"),
        ListPickerKind::Mmproj => crate::t!("dialog.mmproj.title"),
    }
}

/// Label shown next to the cursor while editing a value.
fn list_picker_edit_label(picker: &ListPicker) -> &'static str {
    match picker.kind {
        ListPickerKind::TensorSplit => crate::t!("dialog.tensor_split.manual"),
        _ => "",
    }
}

/// Help line shown below the list (edit-specific help while editing).
fn list_picker_help(picker: &ListPicker) -> Option<Line<'static>> {
    let msg = if picker.editing {
        match picker.kind {
            ListPickerKind::TensorSplit => crate::t!("dialog.tensor_split.help_edit"),
            _ => crate::t!("dialog.tensor_split.help"),
        }
    } else {
        match picker.kind {
            ListPickerKind::SpecType => crate::t!("dialog.spec.help"),
            ListPickerKind::TensorSplit => crate::t!("dialog.tensor_split.help"),
            ListPickerKind::Mmproj => crate::t!("dialog.mmproj.help"),
        }
    };
    Some(Line::from(Span::styled(msg, Style::default().fg(ACCENT))))
}

/// Per-picker footer (the tensor-split detected-GPU line).
fn list_picker_footer(picker: &ListPicker, backend: Backend) -> Option<Line<'static>> {
    if picker.kind != ListPickerKind::TensorSplit {
        return None;
    }
    let vram =
        crate::backend::hardware::gpu_vram_gib_cached(std::time::Duration::from_secs(30), backend);
    if vram.len() >= 2 {
        let list: Vec<String> = vram.iter().map(|v| format!("{}GB", v)).collect();
        Some(Line::from(Span::styled(
            crate::t_fmt!("dialog.tensor_split.gpus", list.join(", ")),
            Style::default().fg(GRAY),
        )))
    } else {
        Some(Line::from(Span::styled(
            crate::t!("dialog.tensor_split.no_gpus"),
            Style::default().fg(GRAY),
        )))
    }
}

/// Single renderer for the generic list picker (`app.list_picker`). Handles the
/// list (selection marker + optional secondary line + scrolling), the inline
/// single-field editor, and the per-picker help/footer — so every list picker
/// shares one renderer regardless of its [`ListPickerKind`].
fn render_list_picker(f: &mut Frame, area: Rect, picker: &mut ListPicker, backend: Backend) {
    let title = Span::styled(
        list_picker_title(picker),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    );

    if picker.editing {
        // Inline single-line editor of the selected value.
        let chars: Vec<char> = picker.edit_buffer.chars().collect();
        let cursor = picker.edit_cursor.min(chars.len());
        let before: String = chars[..cursor].iter().collect();
        let after: String = chars[cursor..].iter().collect();
        let body = vec![
            Line::from(vec![
                Span::styled("> ", Style::default().fg(ACCENT)),
                Span::styled(list_picker_edit_label(picker), Style::default().fg(CYAN)),
            ]),
            Line::from(vec![
                Span::raw("  "),
                Span::styled(before, Style::default().fg(WHITE)),
                Span::styled(
                    chars.get(cursor).copied().unwrap_or(' ').to_string(),
                    Style::default()
                        .fg(BLACK)
                        .bg(ACCENT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(after, Style::default().fg(WHITE)),
            ]),
        ];
        render_picker_popup(
            f,
            area,
            title,
            list_picker_help(picker),
            body,
            list_picker_footer(picker, backend),
            None,
        );
        return;
    }

    // List view: one line per entry, with an optional dimmed secondary label.
    let blocks: Vec<Vec<Line>> = picker
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let marker = if i == picker.selected { "> " } else { "  " };
            let style = if i == picker.selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            // Checkbox rows (e.g. the MMProj picker's "No offload") render a
            // `[x]`/`[ ]` box before the label, like the GPU device picker.
            let mut line = vec![Span::styled(marker, Style::default().fg(ACCENT))];
            if let Some(checked) = e.checkbox {
                line.push(Span::styled(
                    if checked { "[x]" } else { "[ ]" },
                    Style::default().fg(if checked { GREEN } else { DIM_GRAY }),
                ));
                line.push(Span::raw(" "));
            }
            line.push(Span::styled(e.primary.clone(), style));
            if let Some(sec) = &e.secondary {
                line.push(Span::raw("  "));
                line.push(Span::styled(sec.clone(), Style::default().fg(DIM_GRAY)));
            }
            vec![Line::from(line)]
        })
        .collect();
    let (fit, off, _) =
        picker_block_window(area, &blocks, picker.selected, &mut picker.scroll_offset, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();
    let scroll = if picker.entries.len() > fit {
        Some((picker.entries.len(), off, fit))
    } else {
        None
    };
    render_picker_popup(
        f,
        area,
        title,
        list_picker_help(picker),
        lines,
        list_picker_footer(picker, backend),
        scroll,
    );
}

pub fn render_overlays(f: &mut Frame, app: &mut App) -> bool {
    if app.ui.panel_help {
        let area = f.area();
        let w = (area.width as f64 * 0.7).clamp(60.0, 80.0) as u16;
        let h = (area.height as f64 * 0.7).clamp(20.0, 35.0) as u16;
        let help_area = center_rect(area, w, h);
        panel::help::render_panel(f, help_area, app);
        return true;
    }

    // Generic list picker (spec-type, chat-template, tensor-split, …).
    if let Some(picker) = &mut app.list_picker {
        let backend = app.settings.backend;
        render_list_picker(f, f.area(), picker, backend);
        return true;
    }

    if let GlobalMode::CmdLine { cmd_line } = &app.ui.global_mode {
        let area = f.area();
        let max_width = (area.width - 2).max(10) as usize;
        let wrapped = wrap_text(cmd_line, max_width);
        let text = Text::from(wrapped);
        let block = Block::default()
            .title(Span::styled(
                crate::t!("dialog.cmdline.title"),
                Style::default().fg(ACCENT),
            ))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(ACCENT))
            .border_type(BorderType::Rounded);
        f.render_widget(Paragraph::new(text).block(block), area);
        return true;
    }

    if let GlobalMode::Confirmation {
        selected,
        kind,
        display_name,
        detail,
    } = &app.ui.global_mode
    {
        if f.area().height >= 12 {
            render_confirmation(
                f,
                f.area(),
                app,
                *selected,
                *kind,
                display_name,
                detail.as_deref(),
            );
        }
        return true;
    }

    if let GlobalMode::HostPicker { entries, selected } = &app.ui.global_mode {
        render_host_picker(
            f,
            f.area(),
            entries,
            *selected,
            &mut app.picker.host_picker_scroll_offset,
        );
        return true;
    }

    if let GlobalMode::ProfilePicker {
        entries,
        selected,
        profiles,
    } = &app.ui.global_mode
    {
        let selected_profile = profiles.get(*selected);
        render_profile_picker(
            f,
            f.area(),
            entries,
            *selected,
            &app.settings,
            selected_profile,
            &mut app.picker.profile_picker_scroll_offset,
        );
        return true;
    }

    if let GlobalMode::PromptPicker {
        entries,
        selected,
        editing,
        edit_buffer,
        edit_cursor_pos,
        confirm_delete,
    } = &app.ui.global_mode
    {
        render_prompt_picker(
            f,
            f.area(),
            PromptPickerCtx {
                entries,
                selected: *selected,
                editing: *editing,
                edit_buffer,
                edit_cursor_pos: *edit_cursor_pos,
                confirm_delete: *confirm_delete,
                scroll_offset: &mut app.picker.prompt_picker_scroll_offset,
            },
        );
        return true;
    }

    if app.edit.tags_editing {
        render_tags(f, f.area(), app);
        return true;
    }

    if let GlobalMode::BackendPicker { entries, selected } = &app.ui.global_mode {
        render_backend_picker(
            f,
            f.area(),
            entries,
            *selected,
            &mut app.picker.backend_picker_scroll_offset,
        );
        return true;
    }

    if let GlobalMode::BenchTuneSetup {
        config,
        selected_idx,
        editing_field,
        field_edit_buffer,
        field_edit_cursor,
        editing_param,
        editing_param_field,
        param_edit_buffer,
        param_edit_cursor_pos,
        show_matrix,
        matrix_scroll,
    } = &app.ui.global_mode
    {
        if *show_matrix {
            render_bench_tune_matrix(f, f.area(), config, *matrix_scroll);
        } else {
            render_bench_tune_setup(
                f,
                f.area(),
                config,
                *selected_idx,
                *editing_field,
                field_edit_buffer,
                *field_edit_cursor,
                *editing_param,
                *editing_param_field,
                param_edit_buffer,
                *param_edit_cursor_pos,
            );
        }
        return true;
    }

    if matches!(app.ui.global_mode, GlobalMode::RpcManager) {
        render_rpc_manager(f, f.area(), app);
        return true;
    }

    if matches!(app.ui.global_mode, GlobalMode::About) {
        render_about_overlay(f, f.area());
        return true;
    }

    if let GlobalMode::MaxConcurrentPicker { value } = &app.ui.global_mode {
        render_max_concurrent_picker(f, f.area(), app, value);
        return true;
    }

    if let GlobalMode::CtxProposalPicker {
        proposals,
        selected,
        scroll_offset,
        model_name,
        gpu_mem_mib,
    } = &mut app.ui.global_mode
    {
        render_ctx_proposal_picker(
            f,
            f.area(),
            CtxProposalPickerCtx {
                proposals,
                selected: *selected,
                model_name,
                gpu_mem_mib: *gpu_mem_mib,
                scroll_offset,
            },
        );
        return true;
    }

    if let GlobalMode::ChatTemplatePicker { entries, selected } = &app.ui.global_mode {
        render_chat_template_picker(
            f,
            f.area(),
            entries,
            *selected,
            &mut app.picker.chat_template_picker_scroll_offset,
        );
        return true;
    }

    if let GlobalMode::GpuDevicePicker {
        entries,
        selected,
        checked,
        loading,
        error,
    } = &app.ui.global_mode
    {
        render_gpu_device_picker(
            f,
            f.area(),
            GpuDevicePickerCtx {
                entries,
                selected: *selected,
                checked,
                loading: *loading,
                error: error.as_deref(),
                scroll_offset: &mut app.picker.gpu_device_picker_scroll_offset,
            },
        );
        return true;
    }

    if let GlobalMode::ChatTemplateFilePicker { entries, selected } = &app.ui.global_mode {
        render_chat_template_file_picker(f, f.area(), app, entries, *selected);
        return true;
    }

    if let GlobalMode::DirectoryPicker {
        title,
        entries,
        selected,
        scroll_offset,
        current_path,
        confirm_action,
    } = &mut app.ui.global_mode
    {
        render_directory_picker(
            f,
            f.area(),
            title,
            entries,
            *selected,
            scroll_offset,
            current_path,
            *confirm_action,
        );
        return true;
    }

    if let GlobalMode::DashboardPicker {
        enabled,
        port,
        auth_key,
        tls_enabled,
        tls_cert,
        tls_key,
        selected_field,
        editing,
        edit_buffer,
        edit_cursor_pos: _,
    } = &app.ui.global_mode
    {
        render_dashboard_picker(
            f,
            f.area(),
            DashboardPickerCtx {
                enabled: *enabled,
                port,
                auth_key,
                tls_enabled: *tls_enabled,
                tls_cert,
                tls_key,
                selected_field: *selected_field,
                editing: *editing,
                edit_buffer,
            },
        );
        return true;
    }

    if let GlobalMode::ApiEndpointPicker {
        enabled,
        port,
        api_key,
        tls_enabled,
        tls_cert,
        tls_key,
        selected_field,
        editing,
        edit_buffer,
        edit_cursor_pos: _,
    } = &app.ui.global_mode
    {
        render_api_endpoint_picker(
            f,
            f.area(),
            ApiEndpointPickerCtx {
                enabled: *enabled,
                port,
                api_key,
                tls_enabled: *tls_enabled,
                tls_cert,
                tls_key,
                selected_field: *selected_field,
                editing: *editing,
                edit_buffer,
            },
        );
        return true;
    }

    if let GlobalMode::YarnRoPESettings {
        scale,
        freq_base,
        freq_scale,
        selected_field,
        editing,
        edit_buffer,
        edit_cursor_pos,
    } = &app.ui.global_mode
    {
        render_yarn_rope_picker(
            f,
            f.area(),
            app,
            YarnRopePickerCtx {
                scale,
                freq_base,
                freq_scale,
                selected_field: *selected_field,
                editing: *editing,
                edit_buffer,
                edit_cursor_pos: *edit_cursor_pos,
            },
        );
        return true;
    }

    if let GlobalMode::DashboardUrl {
        host,
        ws_port,
        api_port,
        llm_port,
        auth_key,
        ws_enabled,
        tls_enabled,
    } = &app.ui.global_mode
    {
        render_dashboard_url(
            f,
            f.area(),
            app,
            DashboardUrlCtx {
                host,
                ws_port,
                api_port: *api_port,
                llm_port: *llm_port,
                auth_key,
                ws_enabled: *ws_enabled,
                tls_enabled: *tls_enabled,
            },
        );
        return true;
    }

    if let GlobalMode::SearchInput { buffer, cursor_pos } = &app.ui.global_mode {
        render_search_input(f, f.area(), buffer, *cursor_pos);
        return true;
    }

    if let Some(result_idx) = app.bench_tune.bench_tune_output_view {
        render_bench_tune_output(f, f.area(), app, result_idx);
        return true;
    }

    if let GlobalMode::GgufNaming {
        explanation,
        filename: _,
    } = &app.ui.global_mode
    {
        render_gguf_naming_overlay(f, f.area(), explanation);
        return true;
    }

    if let GlobalMode::Onboarding { step } = &app.ui.global_mode {
        onboarding::render_onboarding(f, f.area(), app, *step);
        return true;
    }

    if let GlobalMode::WebSearchPicker {
        enabled,
        engine,
        engine_url,
        api_key,
        memory_enabled,
        selected_field,
        engine_picker_selected,
        editing,
        edit_buffer,
        check_status,
        edit_cursor_pos: _,
    } = &app.ui.global_mode
    {
        render_web_search_picker(
            f,
            f.area(),
            WebSearchPickerCtx {
                enabled: *enabled,
                engine,
                engine_url,
                api_key: api_key.as_deref(),
                memory_enabled: *memory_enabled,
                selected_field: *selected_field,
                engine_picker_selected: *engine_picker_selected,
                editing: *editing,
                edit_buffer,
                check_status,
            },
        );
        return true;
    }

    if let GlobalMode::LlamaServerOptionsPicker {
        port,
        threads,
        threads_batch,
        log_level,
        webui,
        selected_field,
        mode_picker_selected,
        editing,
        edit_buffer,
        edit_cursor_pos: _,
    } = &app.ui.global_mode
    {
        render_llama_server_picker(
            f,
            f.area(),
            LlamaServerPickerCtx {
                port,
                threads: *threads,
                threads_batch: *threads_batch,
                log_level,
                webui: *webui,
                selected_field: *selected_field,
                mode_picker_selected: *mode_picker_selected,
                editing: *editing,
                edit_buffer,
            },
        );
        return true;
    }

    if let GlobalMode::ModelSettingsPicker { entries, selected } = &app.ui.global_mode {
        render_model_settings_picker(f, f.area(), app, entries, *selected);
        return true;
    }

    if let GlobalMode::ProfileCreate {
        name,
        description,
        editing,
        edit_buffer,
        edit_cursor_pos: _,
        field,
    } = &app.ui.global_mode
    {
        render_profile_create(
            f,
            f.area(),
            name,
            description,
            *editing,
            edit_buffer,
            *field,
        );
        return true;
    }

    if let GlobalMode::CommandPalette {
        buffer,
        cursor_pos,
        selected,
    } = &app.ui.global_mode
    {
        render_command_palette(f, f.area(), app, buffer, *cursor_pos, *selected);
        return true;
    }

    false
}

/// Maximum number of action rows visible in the command palette.
const PALETTE_MAX_ROWS: usize = 12;

fn render_command_palette(
    f: &mut Frame,
    area: Rect,
    app: &App,
    buffer: &str,
    cursor_pos: usize,
    selected: usize,
) {
    let entries = crate::tui::command_palette::available_actions(app);
    let matches = crate::tui::command_palette::filter_entries(&entries, buffer);
    let sel = selected.min(matches.len().saturating_sub(1));

    // Input line with an inline cursor.
    let chars: Vec<char> = buffer.chars().collect();
    let cursor_pos = cursor_pos.min(chars.len());
    let cursor_char = chars.get(cursor_pos).copied().unwrap_or(' ');
    let before: String = chars[..cursor_pos].iter().collect();
    let after: String = chars[cursor_pos..].iter().collect();
    let mut input_spans = vec![Span::styled(" ", Style::default().fg(ACCENT))];
    if buffer.is_empty() {
        input_spans.push(Span::styled(
            crate::t!("palette.placeholder"),
            Style::default().fg(DIM_GRAY),
        ));
    } else {
        input_spans.push(Span::raw(before));
        input_spans.push(Span::styled(
            cursor_char.to_string(),
            Style::default().add_modifier(Modifier::REVERSED),
        ));
        input_spans.push(Span::raw(after));
    }

    // Filtered action rows, scrolled to keep the selection visible.
    let visible = matches.len().min(PALETTE_MAX_ROWS);
    let offset = if sel >= visible { sel + 1 - visible } else { 0 };
    let mut rows: Vec<Line> = Vec::new();
    if matches.is_empty() {
        rows.push(Line::from(Span::styled(
            crate::t!("palette.empty"),
            Style::default().fg(DIM_GRAY),
        )));
    } else {
        for (row_pos, &idx) in matches[offset..offset + visible].iter().enumerate() {
            let e = &entries[idx];
            let name = crate::t!(e.name_key);
            let is_selected = row_pos == sel.saturating_sub(offset);
            let name_style = if is_selected {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            };
            let shortcut_style = Style::default().fg(DIM_GRAY).add_modifier(if is_selected {
                Modifier::REVERSED
            } else {
                Modifier::empty()
            });
            rows.push(Line::from(vec![
                Span::styled(name.to_string(), name_style),
                Span::raw("  "),
                Span::styled(e.shortcut.to_string(), shortcut_style),
            ]));
        }
    }

    let list_height = if matches.is_empty() { 1 } else { visible };
    // input + blank + list + blank + footer, plus borders.
    let content = 1 + 1 + list_height + 1 + 1;
    let h = (content + 2).clamp(8, picker_max_height(area)) as u16;
    let h = h.min(area.height);
    let w = PICKER_WIDTH.min(area.width);

    let palette_area = center_rect(area, w, h);
    f.render_widget(Clear, palette_area);

    let title = Span::styled(
        crate::t!("palette.title"),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT))
        .padding(PADDING)
        .title(title);
    let inner = block.inner(palette_area);
    f.render_widget(block, palette_area);

    let mut lines: Vec<Line> = vec![Line::from(input_spans), Line::from("")];
    lines.extend(rows);
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        crate::t!("palette.hint"),
        Style::default().fg(DIM_GRAY),
    )));

    f.render_widget(Paragraph::new(lines), inner);
}

struct WebSearchPickerCtx<'a> {
    enabled: bool,
    engine: &'a str,
    engine_url: &'a str,
    api_key: Option<&'a str>,
    memory_enabled: bool,
    selected_field: i32,
    engine_picker_selected: usize,
    editing: bool,
    edit_buffer: &'a str,
    check_status: &'a Option<crate::tui::app::WebSearchCheckStatus>,
}

fn render_web_search_picker(f: &mut Frame, area: Rect, ctx: WebSearchPickerCtx<'_>) {
    let WebSearchPickerCtx {
        enabled,
        engine,
        engine_url,
        api_key,
        memory_enabled,
        selected_field,
        engine_picker_selected,
        editing,
        edit_buffer,
        check_status,
    } = ctx;
    let engines = ["searxng", "searlo"];
    let mut picker_lines: Vec<Line> = Vec::new();

    if selected_field < -1 {
        for (i, e) in engines.iter().enumerate() {
            let marker = if i == engine_picker_selected {
                "> "
            } else {
                "  "
            };
            let style = if i == engine_picker_selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            picker_lines.push(Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(e.to_string(), style),
            ]));
        }
        render_picker_popup(
            f,
            area,
            Span::styled(
                crate::t!("dialog.web_search.title"),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Some(Line::from(Span::styled(
                crate::t!("dialog.web_search.help"),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ))),
            picker_lines,
            None,
            None,
        );
        return;
    }

    let enabled_marker = if selected_field == -1 { "> " } else { "  " };
    picker_lines.push(Line::from(vec![
        Span::styled(enabled_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.web_search.enabled"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(
            if enabled {
                crate::t!("dialog.web_search.on")
            } else {
                crate::t!("dialog.web_search.off")
            },
            Style::default()
                .fg(if enabled { GREEN } else { DIM_GRAY })
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(""));
    let engine_marker = if selected_field == 0 { "> " } else { "  " };
    let engine_val = if engine_marker == "> " && editing {
        format!("{} ({})", engine, edit_buffer)
    } else {
        engine.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(engine_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.web_search.engine"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(engine_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    let url_marker = if selected_field == 1 { "> " } else { "  " };
    let url_val = if editing && selected_field == 1 {
        format!("{}|", edit_buffer)
    } else if engine_url.is_empty() {
        crate::t!("dialog.web_search.engine_url").to_string()
    } else {
        engine_url.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(url_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.web_search.engine_url"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(url_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    let key_marker = if selected_field == 2 { "> " } else { "  " };
    let key_val = if editing && selected_field == 2 {
        format!("{}|", edit_buffer)
    } else if let Some(k) = api_key {
        if k.is_empty() {
            String::new()
        } else {
            "****".to_string()
        }
    } else {
        String::new()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(key_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.web_search.api_key"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(key_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    // Cross-session memory toggle (field 3).
    let mem_marker = if selected_field == 3 { "> " } else { "  " };
    picker_lines.push(Line::from(vec![
        Span::styled(mem_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.web_search.memory"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(
            if memory_enabled {
                crate::t!("dialog.web_search.on")
            } else {
                crate::t!("dialog.web_search.off")
            },
            Style::default()
                .fg(if memory_enabled { GREEN } else { DIM_GRAY })
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(""));
    // Render validation status
    let validation_text = match check_status {
        Some(crate::tui::app::WebSearchCheckStatus::Checking) => {
            format!(
                "{}{}",
                crate::t!("dialog.web_search.validation"),
                crate::t_fmt!("dialog.web_search.checking")
            )
        }
        Some(crate::tui::app::WebSearchCheckStatus::Ok) => {
            format!(
                "{}{}",
                crate::t!("dialog.web_search.validation"),
                crate::t!("dialog.web_search.ok")
            )
        }
        Some(crate::tui::app::WebSearchCheckStatus::Error(e)) => {
            format!("{}{}", crate::t!("dialog.web_search.validation"), e)
        }
        None => {
            format!(
                "{}{}",
                crate::t!("dialog.web_search.validation"),
                crate::t!("dialog.web_search.unknown")
            )
        }
    };
    picker_lines.push(Line::from(Span::styled(
        validation_text,
        Style::default().fg(ACCENT),
    )));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(Span::styled(
        "📖 https://aginies.github.io/llmtui/web-search.html",
        Style::default().fg(BLUE).underlined(),
    )));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(Span::styled(
        crate::t!("dialog.web_search.help"),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    )));
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.web_search.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        None,
        picker_lines,
        None,
        None,
    );
}

fn render_confirmation(
    f: &mut Frame,
    area: Rect,
    app: &App,
    selected: bool,
    kind: ConfirmationKind,
    display_name: &str,
    detail: Option<&str>,
) {
    let (title, text_lines) = match kind {
        ConfirmationKind::Exit => {
            let loaded_count = app
                .model_states
                .values()
                .filter(|s| matches!(s, crate::models::ModelState::Loaded { .. }))
                .count();
            (
                crate::t!("dialog.exit.title"),
                vec![
                    Line::from(""),
                    Line::from(vec![
                        Span::raw(crate::t!("dialog.exit.message")),
                        Span::raw(" "),
                        Span::styled(
                            format!("{}", loaded_count),
                            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                        ),
                        Span::raw(""),
                    ]),
                    Line::from(crate::t!("dialog.exit.confirm")),
                ],
            )
        }
        ConfirmationKind::Reset => (
            crate::t!("dialog.reset.title"),
            vec![
                Line::from(""),
                Line::from(crate::t!("dialog.reset.message")),
            ],
        ),
        ConfirmationKind::Delete => (
            crate::t!("dialog.delete.title"),
            vec![
                Line::from(""),
                Line::from(vec![
                    Span::raw(crate::t!("dialog.delete.message")),
                    Span::raw(" "),
                    Span::styled(
                        display_name,
                        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("?"),
                ]),
                Line::from(""),
                Line::from(crate::t!("dialog.delete.confirm")),
            ],
        ),
        ConfirmationKind::Unload => (
            crate::t!("dialog.unload.title"),
            vec![
                Line::from(""),
                Line::from(vec![
                    Span::raw(crate::t!("dialog.unload.message")),
                    Span::raw(" "),
                    Span::styled(
                        display_name,
                        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("?"),
                ]),
            ],
        ),
        ConfirmationKind::DeleteBackend => {
            let display_name_backend = if let Some(d) = detail {
                d.split(':').take(2).collect::<Vec<_>>().join(":")
            } else {
                display_name.to_string()
            };
            let display_line = Line::from(vec![
                Span::raw(crate::t!("dialog.delete_backend.message")),
                Span::raw(" "),
                Span::styled(
                    display_name_backend.clone(),
                    Style::default().fg(RED).add_modifier(Modifier::BOLD),
                ),
                Span::raw("?"),
            ]);
            (
                crate::t!("dialog.delete_backend.title"),
                vec![
                    Line::from(""),
                    display_line,
                    Line::from(""),
                    Line::from(crate::t!("dialog.delete_backend.confirm")),
                ],
            )
        }
        ConfirmationKind::DeleteSettingsProfile => (
            crate::t!("dialog.delete_settings_profile.title"),
            vec![
                Line::from(""),
                Line::from(vec![
                    Span::raw(crate::t!("dialog.delete_settings_profile.message")),
                    Span::raw(" "),
                    Span::styled(
                        display_name,
                        Style::default().fg(RED).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("?"),
                ]),
                Line::from(""),
                Line::from(crate::t!("dialog.delete_settings_profile.confirm")),
            ],
        ),
    };
    let mut lines = text_lines;
    lines.push(Line::from(""));
    // Selected option with high contrast style and markers
    let selected_yes = selected;
    let yes_style = if selected_yes {
        Style::default()
            .fg(BLACK)
            .bg(ACCENT)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(WHITE)
    };

    let no_style = if !selected_yes {
        Style::default()
            .fg(BLACK)
            .bg(ACCENT)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(WHITE)
    };

    lines.push(Line::from(vec![
        Span::styled(
            if selected_yes { "> " } else { "  " },
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(crate::t!("dialog.confirm_yes").to_string(), yes_style),
        Span::styled(
            if selected_yes { " <" } else { "  " },
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled(
            if !selected_yes { "> " } else { "  " },
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(crate::t!("dialog.confirm_no").to_string(), no_style),
        Span::styled(
            if !selected_yes { " <" } else { "  " },
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
    ]));
    let w = 70u16;
    let h = (lines.len() as u16 + 6).min(area.height.saturating_sub(4));
    let popup_area = center_rect(area, w.min(area.width), h.min(area.height));
    let block = Block::default()
        .title(title)
        .title_style(Style::default().fg(ACCENT))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(
            if kind == ConfirmationKind::Delete
                || kind == ConfirmationKind::DeleteBackend
                || kind == ConfirmationKind::DeleteSettingsProfile
            {
                RED
            } else {
                ACCENT
            },
        ))
        .border_type(BorderType::Double);
    let popup = Popup::from_parts(popup_area, block);
    popup.render_frame(f);
    f.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: false }),
        popup.inner(),
    );
}

fn render_host_picker(
    f: &mut Frame,
    area: Rect,
    entries: &[(String, String)],
    selected: usize,
    scroll_offset: &mut usize,
) {
    let blocks: Vec<Vec<Line>> = entries
        .iter()
        .enumerate()
        .map(|(i, (ip, iface))| {
            let marker = if i == selected { "> " } else { "  " };
            let style = if i == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            vec![Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(ip.to_string(), style),
                Span::raw("  "),
                Span::styled(format!("({iface})"), Style::default().fg(DIM_GRAY)),
            ])]
        })
        .collect();
    let (fit, off, _) = picker_block_window(area, &blocks, selected, scroll_offset, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();
    let scroll = if entries.len() > fit {
        Some((entries.len(), off, fit))
    } else {
        None
    };
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.host_picker.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(Line::from(Span::styled(
            crate::t!("dialog.host_picker.help"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))),
        lines,
        None,
        scroll,
    );
}

fn render_profile_picker(
    f: &mut Frame,
    area: Rect,
    entries: &[(String, String)],
    selected: usize,
    current_settings: &crate::models::ModelSettings,
    selected_profile: Option<&crate::config::Profile>,
    scroll_offset: &mut usize,
) {
    let blocks: Vec<Vec<Line>> = entries
        .iter()
        .enumerate()
        .map(|(i, (name, desc))| {
            let marker = if i == selected { "> " } else { "  " };
            let style = if i == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            let mut block = vec![Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(name.to_string(), style),
            ])];
            if !desc.is_empty() {
                block.push(Line::from(Span::styled(
                    format!("    {}", desc),
                    Style::default().fg(DIM_GRAY),
                )));
            }
            block
        })
        .collect();
    let mut preview: Vec<Line> = Vec::new();
    if let Some(profile) = selected_profile {
        let preview_parts = profile_settings_parts(profile, current_settings);
        preview.push(Line::from(Span::styled(
            "────────────────────────────────────────────────────────",
            Style::default().fg(DIM_GRAY),
        )));
        preview.push(Line::from(Span::styled(
            crate::t!("dialog.profile_picker.changed"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )));
        if preview_parts.is_empty() {
            preview.push(Line::from(Span::styled(
                crate::t!("dialog.profile_picker.no_changes"),
                Style::default().fg(DIM_GRAY),
            )));
        } else {
            for part in preview_parts {
                preview.push(Line::from(Span::styled(
                    format!("    {}", part),
                    Style::default().fg(CYAN),
                )));
            }
        }
    }
    let (fit, off, _) =
        picker_block_window(area, &blocks, selected, scroll_offset, 2 + preview.len());
    let mut lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();
    lines.extend(preview);
    let scroll = if entries.len() > fit {
        Some((entries.len(), off, fit))
    } else {
        None
    };
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.profile_picker.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(Line::from(Span::styled(
            crate::t!("dialog.profile_picker.help"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))),
        lines,
        None,
        scroll,
    );
}

struct PromptPickerCtx<'a> {
    entries: &'a [(String, String)],
    selected: usize,
    editing: bool,
    edit_buffer: &'a str,
    edit_cursor_pos: usize,
    confirm_delete: bool,
    scroll_offset: &'a mut usize,
}

fn render_prompt_picker(f: &mut Frame, area: Rect, ctx: PromptPickerCtx<'_>) {
    let PromptPickerCtx {
        entries,
        selected,
        editing,
        edit_buffer,
        edit_cursor_pos,
        confirm_delete,
        scroll_offset,
    } = ctx;
    let title = Span::styled(
        crate::t!("dialog.prompt_picker.title"),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    );
    if confirm_delete && selected < entries.len() {
        let name = &entries[selected].0;
        let mut picker_lines: Vec<Line> = vec![Line::from(Span::styled(
            format!("{} {}", crate::t!("dialog.prompt_picker.delete"), name),
            Style::default().fg(RED).add_modifier(Modifier::BOLD),
        ))];
        picker_lines.push(Line::from(""));
        picker_lines.push(Line::from(Span::styled(
            crate::t!("dialog.prompt_picker.confirm"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )));
        render_picker_popup(f, area, title, None, picker_lines, None, None);
        return;
    }
    if editing {
        let mut picker_lines: Vec<Line> = vec![Line::from(Span::styled(
            format!(
                "Editing: {}",
                if selected < entries.len() {
                    entries[selected].0.clone()
                } else {
                    crate::t!("dialog.prompt_picker.new").to_string()
                }
            ),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))];
        picker_lines.push(Line::from(""));
        let content_lines: Vec<&str> = edit_buffer.split('\n').collect();
        let max_lines = picker_max_height(area).saturating_sub(8);
        let cursor_pos = edit_cursor_pos;
        let mut current_char_idx = 0usize;
        for line in content_lines.iter().take(max_lines) {
            let line_chars: Vec<char> = line.chars().collect();
            let line_len = line_chars.len();
            let in_range =
                cursor_pos >= current_char_idx && cursor_pos <= current_char_idx + line_len;
            if in_range {
                let pos_in_line = cursor_pos - current_char_idx;
                let before: String = line_chars.iter().take(pos_in_line).collect();
                let after: String = line_chars.iter().skip(pos_in_line).collect();
                picker_lines.push(Line::from(vec![
                    Span::raw(before),
                    Span::styled(
                        "|",
                        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(after),
                ]));
            } else {
                picker_lines.push(Line::from(Span::raw(line.to_string())));
            }
            current_char_idx += line_len + 1;
        }
        picker_lines.push(Line::from(""));
        picker_lines.push(Line::from(Span::styled(
            crate::t!("dialog.prompt_picker.edit_help"),
            Style::default().fg(CYAN),
        )));
        render_picker_popup(f, area, title, None, picker_lines, None, None);
        return;
    }
    let blocks: Vec<Vec<Line>> = entries
        .iter()
        .enumerate()
        .map(|(i, (name, desc))| {
            let marker = if i == selected { "> " } else { "  " };
            let style = if i == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            let mut block = vec![Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(name.to_string(), style),
            ])];
            if !desc.is_empty() {
                block.push(Line::from(Span::styled(
                    format!("    {}", desc),
                    Style::default().fg(DIM_GRAY),
                )));
            }
            block
        })
        .collect();
    let (fit, off, _) = picker_block_window(area, &blocks, selected, scroll_offset, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();
    let scroll = if entries.len() > fit {
        Some((entries.len(), off, fit))
    } else {
        None
    };
    render_picker_popup(
        f,
        area,
        title,
        Some(Line::from(Span::styled(
            crate::t!("dialog.prompt_picker.list_help"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))),
        lines,
        None,
        scroll,
    );
}

fn render_tags(f: &mut Frame, area: Rect, app: &App) {
    let help_key = if app.edit.tags_insert_mode {
        "dialog.tags.add_help"
    } else {
        "dialog.tags.edit_help"
    };
    let help = Line::from(Span::styled(
        crate::t!(help_key),
        Style::default().fg(DIM_GRAY),
    ));
    let mut modal_lines: Vec<Line> = Vec::new();
    for (i, tag) in app.settings.tags.iter().enumerate() {
        let marker = if Some(i) == app.edit.tags_selected_idx {
            "> "
        } else {
            "  "
        };
        let style = if Some(i) == app.edit.tags_selected_idx {
            Style::default()
                .fg(BLACK)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(WHITE)
        };
        modal_lines.push(Line::from(vec![
            Span::styled(marker, Style::default().fg(ACCENT)),
            Span::styled(tag.clone(), style),
        ]));
    }
    if app.edit.tags_insert_mode {
        modal_lines.push(Line::from(vec![
            Span::styled(
                crate::t!("dialog.tags.new_label"),
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                &app.edit.tags_edit_buffer,
                Style::default().fg(BLACK).bg(ACCENT),
            ),
            Span::styled("_", Style::default().fg(BLACK).bg(ACCENT)),
        ]));
    } else if app.edit.tags_selected_idx.is_some() {
        modal_lines.push(Line::from(vec![
            Span::styled(
                crate::t!("dialog.tags.edit_label"),
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                &app.edit.tags_edit_buffer,
                Style::default().fg(BLACK).bg(ACCENT),
            ),
            Span::styled("_", Style::default().fg(BLACK).bg(ACCENT)),
        ]));
    }
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.tags.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(help),
        modal_lines,
        None,
        None,
    );
}

fn render_backend_picker(
    f: &mut Frame,
    area: Rect,
    entries: &[(crate::models::Backend, Option<String>)],
    selected: usize,
    scroll_offset: &mut usize,
) {
    // GPU detection spawns subprocesses on some platforms; use the TTL cache
    // so the picker doesn't re-detect on every redraw.
    let gpu = crate::backend::hardware::gpu_info_cached(std::time::Duration::from_secs(30));
    let all_models = gpu.models;
    let gpu_info_lines = if all_models.iter().any(|m| m.is_some()) {
        1
    } else {
        0
    };
    let vendors = gpu.vendors;
    let gpu_models: Vec<String> = all_models.iter().filter_map(|m| m.clone()).collect();

    let blocks: Vec<Vec<Line>> = entries
        .iter()
        .enumerate()
        .map(|(real_idx, (backend, tag))| {
            let marker = if real_idx == selected { "> " } else { "  " };
            let is_installed = if tag.is_some() {
                true
            } else {
                crate::backend::hub::is_backend_any_version_installed(*backend)
            };
            let is_recommended = vendors.iter().any(|v| {
                matches!(
                    (v, backend, tag),
                    (GpuVendor::Amd, crate::models::Backend::Rocm, None)
                        | (GpuVendor::Amd, crate::models::Backend::RocmLemonade, None)
                        | (GpuVendor::Amd, crate::models::Backend::StrixHalo, None)
                        | (GpuVendor::Nvidia, crate::models::Backend::Cuda, None)
                        | (GpuVendor::Nvidia, crate::models::Backend::Vulkan, None)
                        | (GpuVendor::Intel, crate::models::Backend::Vulkan, None)
                        | (GpuVendor::Unknown, crate::models::Backend::Cpu, None)
                        | (GpuVendor::Apple, crate::models::Backend::Cpu, None)
                )
            });
            let style = if real_idx == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            let label = match backend {
                crate::models::Backend::Cpu => crate::t!("dialog.backend_picker.cpu"),
                crate::models::Backend::Vulkan => crate::t!("dialog.backend_picker.vulkan"),
                crate::models::Backend::Rocm => crate::t!("dialog.backend_picker.rocm"),
                crate::models::Backend::RocmLemonade => {
                    crate::t!("dialog.backend_picker.rocm_lemonade")
                }
                crate::models::Backend::StrixHalo => {
                    crate::t!("dialog.backend_picker.strix_halo")
                }
                crate::models::Backend::Cuda => crate::t!("dialog.backend_picker.cuda"),
                crate::models::Backend::CpuArm64 => crate::t!("dialog.backend_picker.cpu_arm64"),
                crate::models::Backend::CpuWindows => {
                    crate::t!("dialog.backend_picker.cpu_windows")
                }
                crate::models::Backend::VulkanWindows => {
                    crate::t!("dialog.backend_picker.vulkan_windows")
                }
                crate::models::Backend::CudaWindows12_4 => {
                    crate::t!("dialog.backend_picker.cuda_124")
                }
                crate::models::Backend::CudaWindows13_1 => {
                    crate::t!("dialog.backend_picker.cuda_131")
                }
                crate::models::Backend::HipWindows => {
                    crate::t!("dialog.backend_picker.hip_windows")
                }
                crate::models::Backend::CpuMacosArm64 => {
                    crate::t!("dialog.backend_picker.cpu_macos_arm64")
                }
                crate::models::Backend::CpuMacosX64 => {
                    crate::t!("dialog.backend_picker.cpu_macos_intel")
                }
                crate::models::Backend::Custom => {
                    crate::t!("dialog.backend_picker.custom")
                }
            };
            let display_label = if let Some(t) = tag {
                format!("{} ({})", label, t)
            } else {
                format!("{} (latest/auto)", label)
            };
            let mut line_spans = vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(display_label, style),
            ];
            if tag.is_none() && is_installed {
                line_spans.push(Span::raw("  "));
                line_spans.push(Span::styled(
                    crate::t!("dialog.backend_picker.cached"),
                    Style::default().fg(BLUE),
                ));
            }
            if is_recommended {
                line_spans.push(Span::raw("  "));
                line_spans.push(Span::styled(
                    crate::t!("dialog.backend_picker.recommended"),
                    Style::default().fg(GREEN),
                ));
            }
            vec![Line::from(line_spans)]
        })
        .collect();

    let (fit, actual_scroll, _) =
        picker_block_window(area, &blocks, selected, scroll_offset, 3 + gpu_info_lines);
    let mut picker_lines: Vec<Line> = vec![
        Line::from(Span::styled(
            crate::t!("dialog.backend_picker.select"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            crate::t!("dialog.backend_picker.help"),
            Style::default().fg(ACCENT),
        )),
    ];
    if !gpu_models.is_empty() {
        picker_lines.push(Line::from(vec![
            Span::raw(crate::t!("dialog.backend_picker.hardware")),
            Span::styled(gpu_models.join(", "), Style::default().fg(CYAN)),
        ]));
    }
    picker_lines.push(Line::from(""));
    picker_lines.extend(
        blocks
            .iter()
            .skip(actual_scroll)
            .take(fit)
            .flatten()
            .cloned(),
    );
    let scroll = if entries.len() > fit {
        Some((entries.len(), actual_scroll, fit))
    } else {
        None
    };
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.backend_picker.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        None,
        picker_lines,
        None,
        scroll,
    );
}

fn render_bench_tune_setup(
    f: &mut Frame,
    area: Rect,
    config: &crate::models::BenchTuneConfig,
    selected_idx: usize,
    editing_field: Option<crate::models::BenchTuneField>,
    field_edit_buffer: &str,
    field_edit_cursor: usize,
    editing_param: bool,
    editing_param_field: i32,
    param_edit_buffer: &str,
    param_edit_cursor_pos: usize,
) {
    let w = 90u16;
    let h = 30.min(area.height - 4);
    let popup = Popup::double(
        area,
        w.min(area.width),
        h.min(area.height),
        Span::styled(
            crate::t!("dialog.bench_config.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
    );
    let inner_area = popup.inner();
    popup.render_frame(f);
    let regions = ratatui::layout::Layout::vertical([
        ratatui::layout::Constraint::Length(1), // [0] spacer
        ratatui::layout::Constraint::Length(1), // [1] mode line (iters + tokens)
        ratatui::layout::Constraint::Length(1), // [2] spec-type row
        ratatui::layout::Constraint::Length(1), // [3] spacer
        ratatui::layout::Constraint::Length(5), // [4] prompt box
        ratatui::layout::Constraint::Length(1), // [5] spacer
        ratatui::layout::Constraint::Length(1), // [6] param header
        ratatui::layout::Constraint::Min(0),    // [7] param table
        ratatui::layout::Constraint::Length(7), // [8] footer
    ])
    .split(inner_area);

    // ---- Mode line: Iters + Max Tokens (single-field editing) ----
    let iters_editing = editing_field == Some(crate::models::BenchTuneField::Iters);
    let tokens_editing = editing_field == Some(crate::models::BenchTuneField::NPredict);
    let iters_display = if iters_editing {
        bench_tune_cursor_text(field_edit_buffer, field_edit_cursor)
    } else {
        config.num_iterations.to_string()
    };
    let tokens_display = if tokens_editing {
        bench_tune_cursor_text(field_edit_buffer, field_edit_cursor)
    } else {
        config.n_predict.to_string()
    };
    let mode_line = Line::from(vec![
        Span::styled(
            crate::t!("dialog.bench_config.iters"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            iters_display,
            if iters_editing {
                Style::default().fg(BLACK).bg(CYAN)
            } else {
                Style::default().fg(CYAN)
            },
        ),
        Span::raw(" | "),
        Span::styled(
            crate::t!("dialog.bench_config.max_tokens"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            tokens_display,
            if tokens_editing {
                Style::default().fg(BLACK).bg(CYAN)
            } else {
                Style::default().fg(CYAN)
            },
        ),
    ]);
    f.render_widget(Paragraph::new(mode_line), regions[1]);

    // ---- Spec-type mode selector (cycled with Left/Right) ----
    let spec_line = if let Some(si) = config.spec_type_idx() {
        let p = &config.params_to_test[si];
        let variant = if p.variants.is_empty() {
            "Off".to_string()
        } else {
            let idx = (p.min as usize).min(p.variants.len() - 1);
            p.variants[idx].clone()
        };
        Line::from(vec![
            Span::styled(
                crate::t!("dialog.bench_config.spec"),
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                format!(" {} ", variant),
                Style::default()
                    .fg(BLACK)
                    .bg(CYAN)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                crate::t!("dialog.bench_config.spec_hint"),
                Style::default().fg(DIM_GRAY),
            ),
        ])
    } else {
        Line::default()
    };
    f.render_widget(Paragraph::new(spec_line), regions[2]);

    // ---- Prompt box ----
    let editing_prompt = editing_field == Some(crate::models::BenchTuneField::Prompt);
    let prompt_title = if editing_prompt {
        crate::t!("dialog.bench_config.editing_prompt")
    } else {
        crate::t!("dialog.bench_config.prompt")
    };
    let prompt_lines = if editing_prompt {
        let display = bench_tune_cursor_text(field_edit_buffer, field_edit_cursor);
        vec![
            Line::from(display),
            Line::from(""),
            Line::from(vec![
                Span::styled(
                    format!(" [{} chars] ", field_edit_buffer.len()),
                    Style::default().fg(CYAN),
                ),
                Span::styled(
                    crate::t!("dialog.bench_config.finish"),
                    Style::default().fg(ACCENT),
                ),
            ]),
        ]
    } else {
        let content = if config.prompt.is_empty() {
            crate::t!("dialog.bench_config.empty_prompt").to_string()
        } else {
            config.prompt.clone()
        };
        vec![
            Line::from(content),
            Line::from(vec![Span::styled(
                format!(" [{} chars] ", config.prompt.len()),
                Style::default().fg(DIM_GRAY),
            )]),
        ]
    };
    f.render_widget(
        Paragraph::new(prompt_lines)
            .block(
                Block::default()
                    .title(prompt_title)
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(if editing_prompt {
                        GREEN
                    } else {
                        DIM_GRAY
                    }))
                    .border_type(BorderType::Rounded),
            )
            .wrap(Wrap { trim: true }),
        regions[4],
    );

    // ---- Param header ----
    let param_header_lines: Vec<Line> =
        if editing_param && selected_idx < config.params_to_test.len() {
            let p = &config.params_to_test[selected_idx];
            let field_names = ["Min", "Max", "Step"];
            let active_field_name = if (0..3).contains(&editing_param_field) {
                field_names[editing_param_field as usize]
            } else {
                "Min"
            };
            let mut lines = vec![Line::from(vec![
                Span::raw(crate::t!("dialog.bench_config.select_params")),
                Span::styled(
                    crate::t!("dialog.bench_config.edit_hint"),
                    Style::default().fg(ACCENT),
                ),
                Span::raw(")  "),
                Span::styled(" [Tab: Min → Max → Step] ", Style::default().fg(DIM_GRAY)),
                Span::styled(
                    format!(
                        "{} {}",
                        crate::t!("dialog.bench_config.editing"),
                        active_field_name
                    ),
                    Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
                ),
            ])];
            if p.min >= p.max {
                lines.push(Line::from(Span::styled(
                    crate::t!("dialog.bench_config.error_min"),
                    Style::default().fg(RED),
                )));
            }
            if p.step <= 0.0 {
                lines.push(Line::from(Span::styled(
                    crate::t!("dialog.bench_config.error_step"),
                    Style::default().fg(RED),
                )));
            }
            if p.step >= (p.max - p.min) && (p.max - p.min) > 0.001 {
                lines.push(Line::from(Span::styled(
                    " ⚠ step ≥ range — only 2 values will be tested",
                    Style::default().fg(ACCENT),
                )));
            }
            lines
        } else {
            vec![Line::from(vec![
                Span::raw(crate::t!("dialog.bench_config.params_label")),
                Span::styled(
                    crate::t!("dialog.bench_config.toggle_hint"),
                    Style::default().fg(DIM_GRAY),
                ),
            ])]
        };
    f.render_widget(Paragraph::new(param_header_lines), regions[6]);

    // ---- Param table (spec_type excluded; it lives in the row above) ----
    let spec_idx = config.spec_type_idx();
    let spec_off = config.spec_off();
    let data_rows: Vec<Row> = config
        .params_to_test
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != spec_idx)
        .map(|(i, p)| {
            let marker = if i == selected_idx { ">" } else { " " };
            let is_selected = i == selected_idx;
            let draft_disabled = p.name == "draft_tokens" && spec_off;
            let checkbox = if draft_disabled {
                " - "
            } else if p.enabled {
                "[X]"
            } else {
                "[ ]"
            };
            let name = p.name.replace("_", " ");
            let desc_str = if draft_disabled {
                crate::t!("dialog.bench_config.disabled").to_string()
            } else if editing_param && is_selected {
                let cursor_pos = param_edit_cursor_pos.min(param_edit_buffer.len());
                let before: String = param_edit_buffer.chars().take(cursor_pos).collect();
                let after: String = param_edit_buffer.chars().skip(cursor_pos).collect();
                let fields: Vec<String> = (0..=2)
                    .map(|f| {
                        if f == editing_param_field {
                            format!("[{}{}|]", before, after)
                        } else {
                            match f {
                                0 => format!("{:.2}", p.min),
                                1 => format!("{:.2}", p.max),
                                _ => format!("{:.2}", p.step),
                            }
                        }
                    })
                    .collect();
                format!("[{} {} {}]", fields[0], fields[1], fields[2])
            } else {
                match p.name.as_str() {
                    "flash_attn" => crate::t!("dialog.bench_config.on_off").to_string(),
                    "threads" => format!(
                        "{} to {}, step {}",
                        p.min as u32, p.max as u32, p.step as u32
                    ),
                    "expert_count" => format!(
                        "{} to {}, step {}",
                        p.min as i32, p.max as i32, p.step as i32
                    ),
                    _ => format!("{:.2} to {:.2}, step {:.2}", p.min, p.max, p.step),
                }
            };
            let row_style = if is_selected {
                Style::default().fg(BLACK).bg(ACCENT)
            } else {
                Style::default().fg(WHITE)
            };
            let desc_style = if draft_disabled {
                if is_selected {
                    Style::default().fg(DIM_GRAY).add_modifier(Modifier::DIM)
                } else {
                    Style::default().fg(DIM_GRAY)
                }
            } else if editing_param && is_selected {
                Style::default().fg(BLUE)
            } else {
                Style::default().fg(MID_GRAY)
            };
            Row::new(vec![
                Cell::from(Span::styled(marker, Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    checkbox,
                    if draft_disabled {
                        Style::default().fg(DIM_GRAY)
                    } else if p.enabled {
                        Style::default().fg(GREEN)
                    } else {
                        Style::default().fg(DIM_GRAY)
                    },
                )),
                Cell::from(name),
                Cell::from(Span::styled(desc_str, desc_style)),
            ])
            .style(row_style)
        })
        .collect();
    let table = Table::new(
        data_rows,
        [
            Constraint::Length(2),
            Constraint::Length(4),
            Constraint::Length(18),
            Constraint::Fill(1),
        ],
    );
    f.render_widget(table, regions[7]);

    // ---- Footer ----
    let total_tests = config.get_total_tests_count();
    let num_combinations = config.get_num_combinations();
    let footer_lines = vec![
        Line::from(vec![
            Span::raw(crate::t!("dialog.bench_config.total_tests")),
            Span::styled(
                total_tests.to_string(),
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(" [Alt+P]", Style::default().fg(ACCENT)),
            Span::raw(" Prompt "),
            Span::styled(" [Alt+N]", Style::default().fg(ACCENT)),
            Span::raw(" Tokens "),
            Span::styled(" [Alt+I]", Style::default().fg(ACCENT)),
            Span::raw(" Iters "),
            Span::styled(" [E]", Style::default().fg(ACCENT)),
            Span::raw(" Range "),
            Span::styled(" [Space]", Style::default().fg(ACCENT)),
            Span::raw(crate::t!("dialog.bench_config.toggle")),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                crate::t!("dialog.bench_config.start"),
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                crate::t!("dialog.bench_config.start_text"),
                Style::default().fg(BLACK).bg(ACCENT),
            ),
            Span::raw("  "),
            Span::styled(
                crate::t!("dialog.bench_config.cancel_key"),
                Style::default().fg(ACCENT),
            ),
            Span::raw(crate::t!("dialog.bench_config.cancel")),
        ]),
        Line::from(""),
        Line::from(vec![Span::styled(
            format!(
                "{} {}",
                crate::t!("dialog.bench_config.generates"),
                num_combinations
            ),
            Style::default().fg(DIM_GRAY),
        )]),
    ];
    f.render_widget(
        Paragraph::new(footer_lines).alignment(Alignment::Center),
        regions[8],
    );
}

/// Render an edit buffer with a `|` cursor at the given (char) position.
fn bench_tune_cursor_text(buffer: &str, cursor: usize) -> String {
    let cursor = cursor.min(buffer.chars().count());
    let before: String = buffer.chars().take(cursor).collect();
    let after: String = buffer.chars().skip(cursor).collect();
    format!("{before}|{after}")
}

/// Full-screen preview of every combination the bench tune will run.
fn render_bench_tune_matrix(
    f: &mut Frame,
    area: Rect,
    config: &crate::models::BenchTuneConfig,
    scroll: usize,
) {
    let combos = config.generate_combinations();
    let total = combos.len();

    // Columns: one per enabled param, in a stable display order.
    let display_order = [
        "batch_size",
        "threads",
        "flash_attn",
        "expert_count",
        "spec_type",
        "draft_tokens",
    ];
    let enabled_names: Vec<&str> = display_order
        .iter()
        .copied()
        .filter(|name| {
            config
                .params_to_test
                .iter()
                .any(|p| p.name == *name && p.enabled)
        })
        .collect();

    let block = Block::default()
        .title(Span::styled(
            crate::t_fmt!("dialog.bench_matrix.title", total),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .border_type(BorderType::Double);
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);

    let regions = ratatui::layout::Layout::vertical([
        ratatui::layout::Constraint::Length(1), // column headers
        ratatui::layout::Constraint::Min(0),    // data rows
        ratatui::layout::Constraint::Length(1), // footer hints
    ])
    .split(inner);

    // Header row
    let header_spans: Vec<Span> = std::iter::once(Span::styled(
        format!("{:<4}", "#"),
        Style::default().fg(DIM_GRAY),
    ))
    .chain(enabled_names.iter().map(|name| {
        Span::styled(
            format!("{:<14}", name.replace('_', " ").to_uppercase()),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )
    }))
    .collect();
    f.render_widget(Paragraph::new(Line::from(header_spans)), regions[0]);

    // Data rows (windowed by scroll)
    let visible_height = regions[1].height as usize;
    let max_scroll = total.saturating_sub(visible_height);
    let scroll = scroll.min(max_scroll);
    let data_rows: Vec<Row> = combos
        .iter()
        .enumerate()
        .skip(scroll)
        .take(visible_height)
        .map(|(i, c)| {
            let cells: Vec<Cell> = std::iter::once(Cell::from(Span::styled(
                format!("{:<4}", i + 1),
                Style::default().fg(DIM_GRAY),
            )))
            .chain(enabled_names.iter().map(|name| {
                Cell::from(Span::styled(
                    format!("{:<14}", bench_tune_matrix_cell(c, name)),
                    Style::default().fg(WHITE),
                ))
            }))
            .collect();
            Row::new(cells)
        })
        .collect();

    if !data_rows.is_empty() {
        let constraints: Vec<Constraint> = std::iter::once(Constraint::Length(5))
            .chain(std::iter::repeat_n(
                Constraint::Min(10),
                enabled_names.len(),
            ))
            .collect();
        f.render_widget(Table::new(data_rows, constraints), regions[1]);
    } else {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                crate::t!("dialog.bench_matrix.empty"),
                Style::default().fg(DIM_GRAY),
            ))),
            regions[1],
        );
    }

    // Footer hints
    let footer = Line::from(vec![
        Span::styled(
            crate::t!("dialog.bench_matrix.back"),
            Style::default().fg(ACCENT),
        ),
        Span::raw("   "),
        Span::styled(
            crate::t!("dialog.bench_matrix.scroll"),
            Style::default().fg(DIM_GRAY),
        ),
        Span::raw("   "),
        Span::styled(
            crate::t!("dialog.bench_matrix.start"),
            Style::default().fg(ACCENT),
        ),
        Span::raw("   "),
        Span::styled(
            crate::t!("dialog.bench_matrix.cancel"),
            Style::default().fg(DIM_GRAY),
        ),
    ]);
    f.render_widget(
        Paragraph::new(footer).alignment(Alignment::Center),
        regions[2],
    );
}

/// Format one combination's value for a given param name (for the matrix view).
fn bench_tune_matrix_cell(c: &crate::models::BenchTuneParamValue, name: &str) -> String {
    match name {
        "batch_size" => c
            .batch_size
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".into()),
        "threads" => c
            .threads
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".into()),
        "flash_attn" => match c.flash_attn {
            Some(true) => "on".into(),
            Some(false) => "off".into(),
            None => "-".into(),
        },
        "expert_count" => c
            .expert_count
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".into()),
        "spec_type" => c.spec_type.clone().unwrap_or_else(|| "-".into()),
        "draft_tokens" => c
            .draft_tokens
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".into()),
        _ => "-".into(),
    }
}

fn render_rpc_manager(f: &mut Frame, area: Rect, app: &mut App) {
    let w = (area.width as f64 * 0.8).clamp(70.0, 90.0) as u16;
    let h = (area.height as f64 * 0.8).clamp(20.0, 35.0) as u16;
    let rpc_area = center_rect(area, w, h);
    let workers = &app.config.rpc_workers;
    let worker_lines = panel::rpc_workers::render_all(
        workers,
        app.picker.rpc_workers_selected_idx,
        app.picker.editing_rpc_worker.is_some(),
        &app.picker.rpc_worker_edit_buffer,
        app.picker.rpc_worker_edit_cursor_pos,
        app.picker.editing_rpc_worker_tensor_split.is_some(),
        &app.picker.rpc_worker_tensor_split_buffer,
        app.picker.rpc_worker_tensor_split_cursor_pos,
    );
    let available_height = rpc_area.height.saturating_sub(2);
    let max_offset = worker_lines.len().saturating_sub(available_height as usize) as u16;
    if app.picker.rpc_workers_scroll_offset > max_offset.into() {
        app.picker.rpc_workers_scroll_offset = max_offset.into();
    }
    let start_idx = app.picker.rpc_workers_scroll_offset;
    let visible_lines: Vec<Line> = worker_lines
        .iter()
        .skip(start_idx)
        .take(available_height as usize)
        .cloned()
        .collect();
    let block = Block::default()
        .title(Span::styled(
            crate::t!("dialog.rpc.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
        .border_type(BorderType::Double);
    let popup = Popup::from_parts(rpc_area, block);
    popup.render_frame(f);
    f.render_widget(Paragraph::new(visible_lines), popup.inner());
    if worker_lines.len() > available_height as usize {
        render_vertical_scrollbar(
            f,
            rpc_area,
            worker_lines.len(),
            app.picker.rpc_workers_scroll_offset,
            1,
            2,
        );
    }
}

fn render_about_overlay(f: &mut Frame, area: Rect) {
    let w = (area.width as f64 * 0.6).clamp(50.0, 70.0) as u16;
    let h = 16.min(area.height - 4);
    let about_area = center_rect(area, w, h);
    let about_lines = panel::about::render_about();
    let block = Block::default()
        .title(Span::styled(
            crate::t!("dialog.about.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
        .border_type(BorderType::Double);
    let popup = Popup::from_parts(about_area, block);
    popup.render_frame(f);
    f.render_widget(
        Paragraph::new(about_lines).alignment(Alignment::Center),
        popup.inner(),
    );
}

/// Borrowed view of [`GlobalMode::CtxProposalPicker`] for rendering.
struct CtxProposalPickerCtx<'a> {
    proposals: &'a [crate::models::CtxProposal],
    selected: usize,
    model_name: &'a str,
    gpu_mem_mib: u64,
    scroll_offset: &'a mut usize,
}

/// Display label for a proposed cache type; `None` = disabled (server default).
fn cache_type_label(t: Option<crate::models::CacheQuantType>) -> String {
    t.map(|v| v.to_string())
        .unwrap_or_else(|| crate::t!("dialog.ctx_proposal.cache_off").to_string())
}

/// Localized label for a proposal's trade-off note.
fn proposal_note_label(note: crate::models::ProposalNote) -> &'static str {
    use crate::models::ProposalNote::*;
    match note {
        BestQuality => crate::t!("dialog.ctx_proposal.note.best_quality"),
        BestCtx => crate::t!("dialog.ctx_proposal.note.best_ctx"),
        BestPerf => crate::t!("dialog.ctx_proposal.note.best_perf"),
        BalancedQualityCtx => crate::t!("dialog.ctx_proposal.note.balanced_quality_ctx"),
        BalancedQualityPerf => crate::t!("dialog.ctx_proposal.note.balanced_quality_perf"),
        BalancedCtxPerf => crate::t!("dialog.ctx_proposal.note.balanced_ctx_perf"),
        Balanced => crate::t!("dialog.ctx_proposal.note.balanced"),
    }
}

/// F8 proposal picker: feasible ctx / KV-cache / MTP combinations, best
/// quality first. The ★ marks the first proposal reaching the ctx target.
fn render_ctx_proposal_picker(f: &mut Frame, area: Rect, ctx: CtxProposalPickerCtx) {
    let vram_total = crate::tui::format_size(ctx.gpu_mem_mib * 1024 * 1024);
    let blocks: Vec<Vec<Line>> = ctx
        .proposals
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let is_sel = i == ctx.selected;
            let marker = if is_sel { "> " } else { "  " };
            let base = if is_sel {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            let star = if p.recommended {
                Span::styled("★ ", Style::default().fg(GREEN).add_modifier(Modifier::BOLD))
            } else {
                Span::raw("  ")
            };
            let mut spans = vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                star,
                Span::styled(
                    format!("{} {}", crate::t!("dialog.ctx_proposal.ctx"), crate::tui::format_number(u64::from(p.ctx))),
                    base,
                ),
                Span::styled(
                    format!(
                        "  │ {} {}",
                        crate::t!("dialog.ctx_proposal.cache_k"),
                        cache_type_label(p.cache_k)
                    ),
                    if is_sel { base } else { Style::default().fg(CYAN) },
                ),
                Span::styled(
                    format!(
                        "  │ {} {}",
                        crate::t!("dialog.ctx_proposal.cache_v"),
                        cache_type_label(p.cache_v)
                    ),
                    if is_sel { base } else { Style::default().fg(CYAN) },
                ),
            ];
            if let Some(dt) = p.mtp_draft_tokens {
                spans.push(Span::styled(
                    format!("  │ {} {}", crate::t!("dialog.ctx_proposal.mtp"), dt),
                    if is_sel { base } else { Style::default().fg(MAGENTA) },
                ));
            }
            spans.push(Span::styled(
                format!(
                    "  │ {} {}/{}",
                    crate::t!("dialog.ctx_proposal.vram"),
                    crate::tui::format_size(p.vram_mib * 1024 * 1024),
                    vram_total
                ),
                if is_sel { base } else { Style::default().fg(DIM_GRAY) },
            ));
            spans.push(Span::styled(
                format!("  │ {}", proposal_note_label(p.note)),
                if is_sel {
                    base
                } else {
                    Style::default().fg(GREEN).add_modifier(Modifier::ITALIC)
                },
            ));
            vec![Line::from(spans)]
        })
        .collect();
    let (fit, off, _) = picker_block_window(area, &blocks, ctx.selected, ctx.scroll_offset, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();
    let scroll = if ctx.proposals.len() > fit {
        Some((ctx.proposals.len(), off, fit))
    } else {
        None
    };
    let title = Span::styled(
        crate::t_fmt!("dialog.ctx_proposal.title_model", ctx.model_name),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    );
    let help = Line::from(Span::styled(
        crate::t!("dialog.ctx_proposal.help"),
        Style::default().fg(GRAY),
    ));
    let footer = Line::from(Span::styled(
        crate::t!("dialog.ctx_proposal.legend"),
        Style::default().fg(GRAY),
    ));
    // Size the popup to the widest proposal row so the trailing note is never
    // clipped. +6 accounts for borders, padding and the scrollbar gutter. The
    // title (model name) and legend are left to clip/wrap so a long model name
    // can't blow up the width.
    let content_w = blocks
        .iter()
        .flatten()
        .map(|l| l.width())
        .max()
        .unwrap_or(0) as u16;
    let width = content_w.saturating_add(6).max(PICKER_WIDTH);
    render_picker_popup_w(f, area, width, title, Some(help), lines, Some(footer), scroll);
}

fn render_max_concurrent_picker(f: &mut Frame, area: Rect, app: &App, value: &str) {
    let ctx_len = app.settings.context_length;
    let entered = value.parse::<u32>().unwrap_or(0).clamp(1, 10);
    let per_model = if entered > 0 && ctx_len > 0 {
        ctx_len / entered
    } else {
        ctx_len
    };
    let mut picker_lines: Vec<Line> = Vec::new();
    picker_lines.push(Line::from(vec![Span::raw(crate::t!(
        "dialog.max_concurrent.divides"
    ))]));
    picker_lines.push(Line::from(vec![
        Span::styled(ctx_len.to_string(), Style::default().fg(ACCENT)),
        Span::raw(" / "),
        Span::styled(
            format!("{}", if entered > 0 { entered } else { 1 }),
            Style::default().fg(CYAN),
        ),
        Span::raw(" = "),
        Span::styled(
            format!("{}", per_model),
            Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
        ),
        Span::raw(crate::t!("dialog.max_concurrent.tokens_per_model")),
    ]));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(vec![
        Span::raw(crate::t!("dialog.max_concurrent.value_label")),
        Span::styled(value, Style::default().fg(BLACK).bg(ACCENT)),
    ]));
    let footer = Line::from(vec![
        Span::styled(
            crate::t!("dialog.max_concurrent.confirm"),
            Style::default().fg(BLACK).bg(ACCENT),
        ),
        Span::raw("  "),
        Span::styled(
            crate::t!("dialog.max_concurrent.cancel"),
            Style::default().fg(BLACK).bg(DIM_GRAY),
        ),
    ]);
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.max_concurrent.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        None,
        picker_lines,
        Some(footer),
        None,
    );
}

struct DashboardPickerCtx<'a> {
    enabled: bool,
    port: &'a str,
    auth_key: &'a str,
    tls_enabled: bool,
    tls_cert: &'a str,
    tls_key: &'a str,
    selected_field: i32,
    editing: bool,
    edit_buffer: &'a str,
}

fn render_dashboard_picker(f: &mut Frame, area: Rect, ctx: DashboardPickerCtx<'_>) {
    let DashboardPickerCtx {
        enabled,
        port,
        auth_key,
        tls_enabled,
        tls_cert,
        tls_key,
        selected_field,
        editing,
        edit_buffer,
    } = ctx;
    let mut picker_lines: Vec<Line> = Vec::new();
    let enabled_marker = if selected_field == -1i32 { "> " } else { "  " };
    picker_lines.push(Line::from(vec![
        Span::styled(enabled_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.enabled"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(
            if enabled {
                crate::t!("dialog.dashboard.on")
            } else {
                crate::t!("dialog.dashboard.off")
            },
            Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(""));
    let port_marker = if selected_field == 0i32 { "> " } else { "  " };
    let port_val = if editing && selected_field == 0i32 {
        format!("{}|", edit_buffer)
    } else {
        port.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(port_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.port"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(port_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    let auth_marker = if selected_field == 1i32 { "> " } else { "  " };
    let auth_val = if editing && selected_field == 1i32 {
        format!("{}|", edit_buffer)
    } else if auth_key.is_empty() {
        crate::t!("dialog.dashboard.none").to_string()
    } else {
        auth_key.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(auth_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.auth_key"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(auth_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    let tls_enabled_marker = if selected_field == 2i32 { "> " } else { "  " };
    picker_lines.push(Line::from(vec![
        Span::styled(tls_enabled_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.tls"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(
            if tls_enabled {
                crate::t!("dialog.dashboard.on")
            } else {
                crate::t!("dialog.dashboard.off")
            },
            Style::default()
                .fg(if tls_enabled { GREEN } else { DIM_GRAY })
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(""));
    let tls_cert_marker = if selected_field == 3i32 { "> " } else { "  " };
    let tls_cert_val = if editing && selected_field == 3i32 {
        format!("{}|", edit_buffer)
    } else if tls_cert.is_empty() {
        crate::t!("dialog.dashboard.tls_auto").to_string()
    } else {
        tls_cert.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(tls_cert_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.tls_cert"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(tls_cert_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    let tls_key_marker = if selected_field == 4i32 { "> " } else { "  " };
    let tls_key_val = if editing && selected_field == 4i32 {
        format!("{}|", edit_buffer)
    } else if tls_key.is_empty() {
        crate::t!("dialog.dashboard.tls_auto").to_string()
    } else {
        tls_key.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(tls_key_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.tls_key"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(tls_key_val, Style::default().fg(WHITE)),
    ]));
    let footer = Line::from(vec![Span::styled(
        crate::t!("dialog.dashboard.close"),
        Style::default().fg(BLACK).bg(DIM_GRAY),
    )]);
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.dashboard.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        None,
        picker_lines,
        Some(footer),
        None,
    );
}

struct ApiEndpointPickerCtx<'a> {
    enabled: bool,
    port: &'a str,
    api_key: &'a str,
    tls_enabled: bool,
    tls_cert: &'a str,
    tls_key: &'a str,
    selected_field: i32,
    editing: bool,
    edit_buffer: &'a str,
}

fn render_api_endpoint_picker(f: &mut Frame, area: Rect, ctx: ApiEndpointPickerCtx<'_>) {
    let ApiEndpointPickerCtx {
        enabled,
        port,
        api_key,
        tls_enabled,
        tls_cert,
        tls_key,
        selected_field,
        editing,
        edit_buffer,
    } = ctx;
    let mut picker_lines: Vec<Line> = Vec::new();

    let enabled_marker = if selected_field == -1i32 { "> " } else { "  " };
    picker_lines.push(Line::from(vec![
        Span::styled(enabled_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.enabled"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(
            if enabled {
                crate::t!("dialog.dashboard.on")
            } else {
                crate::t!("dialog.dashboard.off")
            },
            Style::default()
                .fg(if enabled { GREEN } else { DIM_GRAY })
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(""));

    let port_marker = if selected_field == 0i32 { "> " } else { "  " };
    let port_val = if editing && selected_field == 0i32 {
        format!("{}|", edit_buffer)
    } else {
        port.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(port_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.port"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(port_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    let api_key_marker = if selected_field == 1i32 { "> " } else { "  " };
    let api_key_val = if editing && selected_field == 1i32 {
        format!("{}|", edit_buffer)
    } else if api_key.is_empty() {
        crate::t!("dialog.dashboard.none").to_string()
    } else {
        api_key.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(api_key_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("panel.server.api_key"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(api_key_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    let tls_enabled_marker = if selected_field == 2i32 { "> " } else { "  " };
    picker_lines.push(Line::from(vec![
        Span::styled(tls_enabled_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.tls"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            if tls_enabled {
                crate::t!("dialog.dashboard.on")
            } else {
                crate::t!("dialog.dashboard.off")
            },
            Style::default()
                .fg(if tls_enabled { GREEN } else { DIM_GRAY })
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(""));

    let tls_cert_marker = if selected_field == 3i32 { "> " } else { "  " };
    let tls_cert_val = if editing && selected_field == 3i32 {
        format!("{}|", edit_buffer)
    } else if tls_cert.is_empty() {
        crate::t!("dialog.dashboard.tls_auto").to_string()
    } else {
        tls_cert.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(tls_cert_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.tls_cert"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(tls_cert_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    let tls_key_marker = if selected_field == 4i32 { "> " } else { "  " };
    let tls_key_val = if editing && selected_field == 4i32 {
        format!("{}|", edit_buffer)
    } else if tls_key.is_empty() {
        crate::t!("dialog.dashboard.tls_auto").to_string()
    } else {
        tls_key.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(tls_key_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.dashboard.tls_key"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(tls_key_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(Span::styled(
        crate::t!("dialog.api_endpoint.help"),
        Style::default().fg(ACCENT),
    )));
    let footer = Line::from(vec![Span::styled(
        crate::t!("dialog.dashboard.close"),
        Style::default().fg(BLACK).bg(DIM_GRAY),
    )]);
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("panel.server.api_endpoint"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        None,
        picker_lines,
        Some(footer),
        None,
    );
}

struct DashboardUrlCtx<'a> {
    host: &'a str,
    ws_port: &'a str,
    api_port: u16,
    llm_port: u16,
    auth_key: &'a str,
    ws_enabled: bool,
    tls_enabled: bool,
}

fn render_dashboard_url(f: &mut Frame, area: Rect, app: &App, ctx: DashboardUrlCtx<'_>) {
    let DashboardUrlCtx {
        host,
        ws_port,
        api_port,
        llm_port,
        auth_key,
        ws_enabled,
        tls_enabled,
    } = ctx;
    let modal_area = Rect {
        x: 0,
        y: 0,
        width: area.width,
        height: area.height,
    };
    f.render_widget(Clear, modal_area);
    let host_val = crate::models::format_host(host);
    let backend_str = format!("{}", app.settings.backend);
    let threads_str = app.settings.threads.to_string();
    let threads_batch_str = app.settings.threads_batch.to_string();
    let mode_str = format!("{}", app.server_mode);
    let api_str = if app.settings.api_endpoint_enabled {
        format!("Enabled (Port {})", app.settings.api_endpoint_port)
    } else {
        "Disabled".to_string()
    };
    let rpc_workers_count = app.config.rpc_workers.iter().filter(|w| w.selected).count();
    let rpc_str = if rpc_workers_count > 0 {
        format!("{} active", rpc_workers_count)
    } else {
        "None".to_string()
    };
    let api_url = format!(
        "{}://{}:{}",
        if tls_enabled { "https" } else { "http" },
        host_val,
        api_port
    );
    let metrics_url = format!("http://{}:{}/metrics", host_val, llm_port);
    let webui_url = format!("http://{}:{}/", host_val, llm_port);
    let mut dashboard_url = format!(
        "{}://{}:{}/dashboard",
        if tls_enabled { "https" } else { "http" },
        host,
        ws_port
    );
    // The dashboard requires the auth key as a query param.
    if !auth_key.is_empty() {
        dashboard_url.push_str(&format!("?key={}", auth_key));
    }
    // Chat URL shown without the key: the page prompts for it (stored in
    // browser localStorage) instead of leaking the key in the URL.
    let chat_url = format!(
        "{}://{}:{}/chat",
        if tls_enabled { "https" } else { "http" },
        host_val,
        api_port
    );
    let agent_url = format!(
        "{}://{}:{}/v1",
        if tls_enabled { "https" } else { "http" },
        host_val,
        api_port
    );
    let mut picker_lines: Vec<Line> = Vec::new();
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.host"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(host_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.backend"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(&backend_str, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.threads"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(&threads_str, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.threads_batch"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(&threads_batch_str, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.mode"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(&mode_str, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            format!("{} ", crate::t!("dialog.dashboard_url.tls")),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            if tls_enabled { "On" } else { "Off" },
            Style::default().fg(if tls_enabled { WHITE } else { DIM_GRAY }),
        ),
    ]));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.api_endpoint"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(api_str, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.rpc_workers"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(&rpc_str, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.dashboard"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            if ws_enabled {
                format!("Enabled (Port {})", ws_port)
            } else {
                "Disabled".to_string()
            },
            Style::default().fg(if ws_enabled { WHITE } else { DIM_GRAY }),
        ),
    ]));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(vec![
        Span::styled(
            format!("{} ", crate::t!("dialog.dashboard_url.api_url")),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            &api_url,
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            format!("{} ", crate::t!("dialog.dashboard_url.metrics_url")),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            &metrics_url,
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            format!("{} ", crate::t!("dialog.dashboard_url.webui_url")),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            &webui_url,
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(vec![
        Span::styled(
            format!("{} ", crate::t!("dialog.dashboard_url.dashboard_url")),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            &dashboard_url,
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ),
    ]));
    // Chat URL is only shown when the web chat UI is enabled.
    if app.settings.chat_ui_enabled {
        picker_lines.push(Line::from(vec![
            Span::styled(
                format!("{} ", crate::t!("dialog.dashboard_url.chat_url")),
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                &chat_url,
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
        ]));
    }
    picker_lines.push(Line::from(vec![
        Span::styled(
            crate::t!("dialog.dashboard_url.agent_url"),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            &agent_url,
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ),
    ]));
    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(vec![Span::styled(
        crate::t!("dialog.dashboard_url.close"),
        Style::default().fg(BLACK).bg(DIM_GRAY),
    )]));
    let longest_line = picker_lines.iter().map(|l| l.width()).max().unwrap_or(0);
    let w = 72u16
        .max(longest_line.saturating_add(4).min(u16::MAX as usize) as u16)
        .min(area.width);
    let h = 27u16.min(area.height.saturating_sub(4));
    let picker_area = Rect {
        x: area.width.saturating_sub(w) / 2,
        y: area.height.saturating_sub(h) / 2,
        width: w,
        height: h,
    };
    render_popup(
        f,
        picker_area,
        Span::styled(
            crate::t!("dialog.dashboard_url.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        picker_lines,
        BorderType::Rounded,
        true,
    );
}

fn render_bench_tune_output(f: &mut Frame, area: Rect, app: &App, result_idx: usize) {
    if let Some(result) = app.bench_tune.bench_tune_results.get(result_idx) {
        let modal_area = Rect {
            x: 0,
            y: 0,
            width: area.width,
            height: area.height,
        };
        f.render_widget(Clear, modal_area);
        let p_str = if format_bench_params(&result.params, false).is_empty() {
            crate::t!("dialog.bench_result.baseline").to_string()
        } else {
            format_bench_params(&result.params, false).join(", ")
        };
        let main_title = Line::from(vec![
            Span::styled(
                crate::t!("dialog.bench_result.title"),
                Style::default().fg(ACCENT),
            ),
            Span::styled(
                p_str,
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
        ]);
        let settings = result.base_settings.as_ref();
        let param_rows: Vec<Row> = vec![
            Row::new(vec![
                Cell::from(Span::styled("context_length", Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    settings
                        .map(|s| {
                            format_context_k(s.context_length, s.rope_yarn_enabled, s.rope_scale)
                        })
                        .unwrap_or_else(|| {
                            result
                                .params
                                .context_length
                                .map(|v| format_context_k(v, false, 1.0))
                                .unwrap_or_else(|| "-".to_string())
                        }),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("batch_size", Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    settings
                        .map(|s| s.batch_size.to_string())
                        .unwrap_or_else(|| {
                            result
                                .params
                                .batch_size
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "-".to_string())
                        }),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("flash_attn", Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    settings
                        .map(|s| {
                            if s.flash_attn {
                                "on".to_string()
                            } else {
                                "off".to_string()
                            }
                        })
                        .unwrap_or_else(|| {
                            result
                                .params
                                .flash_attn
                                .map(|v| {
                                    if v {
                                        "on".to_string()
                                    } else {
                                        "off".to_string()
                                    }
                                })
                                .unwrap_or_else(|| "-".to_string())
                        }),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("threads", Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    settings.map(|s| s.threads.to_string()).unwrap_or_else(|| {
                        result
                            .params
                            .threads
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "-".to_string())
                    }),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("expert_count", Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    settings
                        .map(|s| s.expert_count.to_string())
                        .unwrap_or_else(|| {
                            result
                                .params
                                .expert_count
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "-".to_string())
                        }),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("spec_type", Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    settings
                        .as_ref()
                        .map(|s| {
                            if s.spec_type.is_empty() {
                                "-".to_string()
                            } else {
                                s.spec_type.clone()
                            }
                        })
                        .unwrap_or_else(|| {
                            result
                                .params
                                .spec_type
                                .as_ref()
                                .map(|s| {
                                    if s.is_empty() {
                                        "-".to_string()
                                    } else {
                                        s.clone()
                                    }
                                })
                                .unwrap_or_else(|| "-".to_string())
                        }),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("draft_tokens", Style::default().fg(ACCENT))),
                Cell::from(Span::styled(
                    settings
                        .map(|s| s.draft_tokens.to_string())
                        .unwrap_or_else(|| {
                            result
                                .params
                                .draft_tokens
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "-".to_string())
                        }),
                    Style::default().fg(CYAN),
                )),
            ]),
        ];
        let params_table = Table::new(param_rows, [Constraint::Fill(1), Constraint::Fill(1)])
            .header(Row::new(vec![
                Cell::from(Span::styled(
                    "Parameter",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )),
                Cell::from(Span::styled(
                    crate::t!("dialog.gguf.value"),
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )),
            ]))
            .block(
                Block::default()
                    .title(crate::t!("dialog.bench_result.parameters"))
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(CYAN))
                    .border_type(BorderType::Rounded),
            );
        let output_idx = app
            .bench_tune
            .bench_tune_output_index
            .min(result.outputs.len().saturating_sub(1));
        let metrics_for_output = result
            .per_iteration_metrics
            .get(output_idx)
            .unwrap_or(&result.metrics);
        let metric_rows: Vec<Row> = vec![
            Row::new(vec![
                Cell::from(Span::styled("prompt_tps", Style::default().fg(GREEN))),
                Cell::from(Span::styled(
                    format!("{:.2}", metrics_for_output.prompt_tps),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("gen_tps", Style::default().fg(GREEN))),
                Cell::from(Span::styled(
                    format!("{:.2}", metrics_for_output.generation_tps),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("combined_tps", Style::default().fg(GREEN))),
                Cell::from(Span::styled(
                    format!("{:.2}", metrics_for_output.combined_tps),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled("latency/token", Style::default().fg(GREEN))),
                Cell::from(Span::styled(
                    format!("{:.2} ms", metrics_for_output.latency_per_token),
                    Style::default().fg(CYAN),
                )),
            ]),
            Row::new(vec![
                Cell::from(Span::styled(
                    "prompt_processing",
                    Style::default().fg(GREEN),
                )),
                Cell::from(Span::styled(
                    format!("{:.2} ms", metrics_for_output.prompt_processing_time),
                    Style::default().fg(CYAN),
                )),
            ]),
        ];
        let metrics_table = Table::new(metric_rows, [Constraint::Fill(1), Constraint::Fill(1)])
            .header(Row::new(vec![
                Cell::from(Span::styled(
                    "Metric",
                    Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
                )),
                Cell::from(Span::styled(
                    crate::t!("dialog.gguf.value"),
                    Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
                )),
            ]))
            .block(
                Block::default()
                    .title(format!(
                        " Metrics (Iter {}/{}) ",
                        output_idx + 1,
                        result.outputs.len()
                    ))
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(CYAN))
                    .border_type(BorderType::Rounded),
            );
        let output_lines: Vec<Line> = if !result.outputs.is_empty() {
            result.outputs[output_idx]
                .lines()
                .map(|l: &str| Line::from(l.to_string()))
                .collect()
        } else {
            vec![Line::from(crate::t!("dialog.bench_result.no_output"))]
        };
        let title_area = Rect {
            x: 0,
            y: 0,
            width: area.width,
            height: 1,
        };
        f.render_widget(
            Paragraph::new(main_title).alignment(Alignment::Center),
            title_area,
        );
        let top_height = 11;
        let left_width = area.width / 2;
        let right_width = area.width - left_width;
        let left_area = Rect {
            x: 0,
            y: 1,
            width: left_width,
            height: top_height,
        };
        f.render_widget(params_table, left_area);
        let metrics_area = Rect {
            x: left_width,
            y: 1,
            width: right_width,
            height: top_height,
        };
        f.render_widget(metrics_table, metrics_area);
        let output_y = 1 + top_height;
        let cmd_text = result.server_command.as_deref().unwrap_or("-");
        let command_height = if !cmd_text.is_empty() && cmd_text != "-" && area.height >= 18 {
            let available_width = area.width.saturating_sub(4); // border + padding
            let wrapped_lines: usize = cmd_text
                .lines()
                .map(|line| {
                    let line_width = line.width() as u16;
                    if line_width <= available_width {
                        1
                    } else {
                        ((line_width as f64 / available_width as f64).ceil()) as usize
                    }
                })
                .sum();
            let required_height = wrapped_lines as u16 + 2; // border top + bottom
            let max_height = area
                .height
                .saturating_sub(1 + top_height + 1 + output_y + 1); // leave room for output + controls
            required_height.min(max_height).max(2)
        } else {
            0
        };
        let command_y = output_y;
        if command_height > 0 {
            let command_area = Rect {
                x: 0,
                y: command_y,
                width: area.width,
                height: command_height,
            };
            let command_block = Block::default()
                .title(crate::t!("dialog.bench_result.server_cmd"))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(ACCENT))
                .border_type(BorderType::Rounded);
            f.render_widget(
                Paragraph::new(cmd_text.to_string())
                    .block(command_block)
                    .wrap(Wrap { trim: true }),
                command_area,
            );
        }
        let output_y = output_y + command_height;
        let controls_height = 1;
        if output_y < area.height.saturating_sub(controls_height) {
            let output_area = Rect {
                x: 0,
                y: output_y,
                width: area.width,
                height: area.height.saturating_sub(output_y + controls_height),
            };
            let output_block = Block::default()
                .title(crate::t!("dialog.bench_result.output"))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(CYAN))
                .border_type(BorderType::Rounded);
            if !output_lines.is_empty() {
                let scroll = app.bench_tune.bench_tune_output_scroll as u16;
                f.render_widget(
                    Paragraph::new(output_lines)
                        .block(output_block)
                        .wrap(Wrap { trim: false })
                        .scroll((scroll, 0)),
                    output_area,
                );
            } else {
                f.render_widget(
                    Paragraph::new(output_lines).block(output_block),
                    output_area,
                );
            }
        }
        let mut absolute_idx = 0;
        let mut total_outputs = 0;
        for (r_idx, r) in app.bench_tune.bench_tune_results.iter().enumerate() {
            if r_idx < result_idx {
                absolute_idx += r.outputs.len();
            }
            total_outputs += r.outputs.len();
        }
        absolute_idx += output_idx + 1;
        let controls = Line::from(vec![
            Span::styled(
                crate::t!("dialog.bench_result.close"),
                Style::default().fg(BLACK).bg(ACCENT),
            ),
            Span::raw("  "),
            Span::styled("[j/k] scroll  ", Style::default().fg(ACCENT)),
            Span::raw("  "),
            Span::styled("[←] prev   ", Style::default().fg(ACCENT)),
            Span::styled(
                format!("({}/{})", absolute_idx, total_outputs),
                Style::default().fg(ACCENT),
            ),
            Span::raw("  "),
            Span::styled("[→] next  ", Style::default().fg(ACCENT)),
        ]);
        let controls_area = Rect {
            x: 0,
            y: area.height.saturating_sub(1),
            width: area.width,
            height: 1,
        };
        f.render_widget(
            Paragraph::new(controls).alignment(Alignment::Center),
            controls_area,
        );
    }
}

fn render_search_input(f: &mut Frame, area: Rect, buffer: &str, cursor_pos: usize) {
    let w: u16 = 60;
    let h: u16 = (9.min(area.height.saturating_sub(4))).max(7);
    let popup_area = center_rect(area, w, h);
    let clamped_pos = cursor_pos.min(buffer.len());
    let before: String = buffer.chars().take(clamped_pos).collect();
    let after: String = buffer.chars().skip(clamped_pos).collect();
    let picker_lines: Vec<Line> = vec![
        Line::from(Span::styled(
            crate::t!("dialog.search.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                crate::t!("dialog.search.label"),
                Style::default().fg(ACCENT),
            ),
            Span::styled(before, Style::default().fg(WHITE)),
            Span::styled(
                "|",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(after, Style::default().fg(WHITE)),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                crate::t!("dialog.search.execute"),
                Style::default().fg(BLACK).bg(ACCENT),
            ),
            Span::raw("  "),
            Span::styled(
                crate::t!("dialog.max_concurrent.cancel"),
                Style::default().fg(BLACK).bg(DIM_GRAY),
            ),
        ]),
    ];
    render_popup(
        f,
        popup_area,
        Span::raw(crate::t!("panel.title.search_input")),
        picker_lines,
        BorderType::Rounded,
        false,
    );
}

fn render_gguf_naming_overlay(
    f: &mut Frame,
    area: Rect,
    explanation: &crate::tui::gguf_naming::GgufExplanation,
) {
    let title_len = explanation.model_family.chars().count().max(20) as u16;
    let w = (title_len + 40).clamp(70, 100).min(area.width - 4);
    let h = (explanation.segments.len() as u16 + 10)
        .clamp(12, 35)
        .min(area.height - 4);

    let mut lines: Vec<Line> = Vec::new();

    // Title
    lines.push(Line::from(Span::styled(
        &explanation.model_family,
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));

    // Table header
    let header_style = Style::default().fg(ACCENT).add_modifier(Modifier::BOLD);
    let segment_header = crate::t!("dialog.gguf.segment");
    let value_header = crate::t!("dialog.gguf.value");
    let desc_header = crate::t!("dialog.gguf.description");

    // Calculate column widths
    let max_label_width = explanation
        .segments
        .iter()
        .map(|s| s.label.chars().count())
        .max()
        .unwrap_or(7) as u16;
    let max_label_width = max_label_width.max(segment_header.chars().count() as u16);

    let label_w = max_label_width + 1;
    let value_w = 8;
    let desc_w = w - label_w - value_w - 6;

    lines.push(Line::from(vec![
        Span::styled(
            format!("{:<width$}", segment_header, width = label_w as usize),
            header_style,
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:<width$}", value_header, width = value_w as usize),
            header_style,
        ),
        Span::raw("  "),
        Span::styled(desc_header, header_style),
    ]));
    lines.push(Line::from(Span::styled(
        format!(
            "{}  {}  {}",
            "─".repeat(label_w as usize),
            "─".repeat(value_w as usize),
            "─".repeat(desc_w as usize)
        ),
        Style::default().fg(DIM_GRAY),
    )));

    // Segments
    for segment in &explanation.segments {
        let header_spans: Vec<Span> = vec![
            Span::styled(
                format!("{:<width$}", segment.label, width = label_w as usize),
                Style::default().fg(CYAN),
            ),
            Span::raw("  "),
            Span::styled(
                format!("{:<width$}", segment.value, width = value_w as usize),
                Style::default().fg(WHITE),
            ),
            Span::raw("  "),
        ];

        let desc_text = &segment.description;
        let available_w = desc_w as usize;

        if desc_text.width() <= available_w {
            // Fits on one line
            let mut combined = header_spans.clone();
            combined.push(Span::styled(
                desc_text.clone(),
                Style::default().fg(DESCRIPTION_GRAY),
            ));
            lines.push(Line::from(combined));
        } else {
            // Wrap description into multiple lines
            let mut remaining: &str = desc_text;
            let mut first_line = true;
            while !remaining.is_empty() {
                let mut line_spans = if first_line {
                    header_spans.clone()
                } else {
                    vec![Span::raw(
                        " ".repeat(label_w as usize + 2 + value_w as usize + 2),
                    )]
                };

                // Find how many chars fit in available_w based on display width
                let mut display_width = 0;
                let mut byte_count = 0;
                for (i, ch) in remaining.char_indices() {
                    let ch_width = ch.to_string().width();
                    if display_width + ch_width > available_w {
                        break;
                    }
                    display_width += ch_width;
                    byte_count = i + ch.len_utf8();
                }

                if byte_count == 0 {
                    // Single char exceeds width — force it
                    byte_count = remaining
                        .char_indices()
                        .next()
                        .map(|(i, _)| i + 1)
                        .unwrap_or(remaining.len());
                }

                let line_text = &remaining[..byte_count];
                line_spans.push(Span::styled(
                    line_text.to_string(),
                    Style::default().fg(DESCRIPTION_GRAY),
                ));
                lines.push(Line::from(line_spans));

                remaining = &remaining[byte_count..];
                if remaining.is_empty() {
                    break;
                }
                // Trim leading space for continuation lines
                if let Some((i, _)) = remaining.char_indices().next()
                    && remaining[i..].starts_with(' ')
                {
                    remaining = &remaining[i + 1..];
                }
                first_line = false;
            }
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![Span::styled(
        crate::t!("dialog.gguf.close"),
        Style::default().fg(ACCENT),
    )]));

    let popup = Popup::double(
        area,
        w,
        h,
        Span::styled(
            crate::t!("dialog.gguf.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
    );
    popup.render_frame(f);
    f.render_widget(Paragraph::new(lines), popup.inner());
}

fn wrap_text(text: &str, max_width: usize) -> String {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let word_width = word.width();
        let current_width = current.width();
        if current.is_empty() {
            current.push_str(word);
        } else if current_width + 1 + word_width > max_width {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        } else {
            current.push(' ');
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines.join("\n")
}

struct YarnRopePickerCtx<'a> {
    scale: &'a str,
    freq_base: &'a str,
    freq_scale: &'a str,
    selected_field: i32,
    editing: bool,
    edit_buffer: &'a str,
    edit_cursor_pos: usize,
}

fn render_yarn_rope_picker(f: &mut Frame, area: Rect, app: &App, ctx: YarnRopePickerCtx<'_>) {
    let YarnRopePickerCtx {
        scale,
        freq_base,
        freq_scale,
        selected_field,
        editing,
        edit_buffer,
        edit_cursor_pos,
    } = ctx;
    let mut picker_lines: Vec<Line> = Vec::new();

    let fields = [
        (
            crate::t!("dialog.yarn.label"),
            format!("{}", app.settings.rope_yarn_enabled),
            -1,
        ),
        ("rope_scale", scale.to_string(), 0),
        ("rope_freq_base", freq_base.to_string(), 1),
        ("rope_freq_scale", freq_scale.to_string(), 2),
    ];

    for (name, val, field_idx) in fields.iter() {
        let marker = if *field_idx == selected_field {
            "> "
        } else {
            "  "
        };
        let is_selected = *field_idx == selected_field;

        let display_val = if editing && is_selected {
            let cursor_pos = edit_cursor_pos.min(edit_buffer.len());
            let before: String = edit_buffer.chars().take(cursor_pos).collect();
            let after: String = edit_buffer.chars().skip(cursor_pos).collect();
            format!("{}|{}", before, after)
        } else {
            val.clone()
        };

        let style = if is_selected {
            Style::default()
                .fg(BLACK)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(WHITE)
        };
        picker_lines.push(Line::from(vec![
            Span::styled(marker, Style::default().fg(ACCENT)),
            Span::styled(format!("{}: ", name), Style::default().fg(CYAN)),
            Span::styled(display_val, style),
        ]));
    }

    let rope_scale_val = scale.parse::<f32>().unwrap_or(1.0);
    let freq_base_val = freq_base.parse::<f32>().unwrap_or(0.0);
    let freq_scale_val = freq_scale.parse::<f32>().unwrap_or(1.0);
    let rope_scale_display = rope_scale_val;
    let ctx = app.settings.context_length;
    let effective_ctx = if app.settings.rope_yarn_enabled && rope_scale_display > 1.0 {
        (ctx as f64 * rope_scale_display as f64) as u32
    } else {
        ctx
    };
    let ctx_display = if app.settings.rope_yarn_enabled && rope_scale_display > 1.001 {
        format!(
            "{} * {:.2} = {} tokens",
            ctx, rope_scale_display, effective_ctx
        )
    } else {
        format!("{} tokens (no scaling)", ctx)
    };

    picker_lines.push(Line::from(""));
    picker_lines.push(Line::from(Span::styled(
        format!(
            "scale={:.2} base={:.2} scale_f={:.2}",
            rope_scale_display, freq_base_val, freq_scale_val
        ),
        Style::default().fg(DIM_GRAY),
    )));
    picker_lines.push(Line::from(Span::styled(
        format!(
            "{} {}",
            crate::t!("dialog.yarn.effective_context"),
            ctx_display
        ),
        Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
    )));

    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.yarn.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(Line::from(Span::styled(
            crate::t!("dialog.yarn.help"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))),
        picker_lines,
        None,
        None,
    );
}

fn render_chat_template_picker(
    f: &mut Frame,
    area: Rect,
    entries: &[String],
    selected: usize,
    scroll_offset: &mut usize,
) {
    let blocks: Vec<Vec<Line>> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let marker = if i == selected { "> " } else { "  " };
            let style = if i == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            vec![Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(entry, style),
            ])]
        })
        .collect();
    let (fit, off, _) = picker_block_window(area, &blocks, selected, scroll_offset, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();
    let scroll = if entries.len() > fit {
        Some((entries.len(), off, fit))
    } else {
        None
    };
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.chat_template.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(Line::from(Span::styled(
            crate::t!("dialog.chat_template.help"),
            Style::default().fg(ACCENT),
        ))),
        lines,
        None,
        scroll,
    );
}

/// Multi-select picker of GPU devices (from `llama-server --list-devices`).
///
/// Entry 0 is the special "(default) — all devices" option; selecting it (or
/// leaving everything unchecked) means an empty `devices` list, i.e. let
/// llama.cpp use all detected devices.
struct GpuDevicePickerCtx<'a> {
    entries: &'a [(String, String)],
    selected: usize,
    checked: &'a [bool],
    loading: bool,
    error: Option<&'a str>,
    scroll_offset: &'a mut usize,
}

fn render_gpu_device_picker(f: &mut Frame, area: Rect, ctx: GpuDevicePickerCtx<'_>) {
    let GpuDevicePickerCtx {
        entries,
        selected,
        checked,
        loading,
        error,
        scroll_offset,
    } = ctx;
    let mut blocks: Vec<Vec<Line>> = Vec::new();

    if let Some(err) = error {
        blocks.push(vec![Line::from(Span::styled(
            format!("{}: {}", crate::t!("dialog.gpu_devices.error"), err),
            Style::default().fg(RED),
        ))]);
    } else if loading {
        blocks.push(vec![Line::from(Span::styled(
            crate::t!("dialog.gpu_devices.loading").to_string(),
            Style::default().fg(DIM_GRAY),
        ))]);
    } else if entries.is_empty() {
        blocks.push(vec![Line::from(Span::styled(
            crate::t!("dialog.gpu_devices.none").to_string(),
            Style::default().fg(RED),
        ))]);
    } else {
        for (i, (name, info)) in entries.iter().enumerate() {
            let is_default = i == 0;
            // The default entry is "active" when no real device is checked.
            let is_checked = if is_default {
                checked.iter().enumerate().all(|(j, c)| j == 0 || !c)
            } else {
                checked.get(i).copied().unwrap_or(false)
            };
            let box_char = if is_checked { "[x]" } else { "[ ]" };
            let marker = if i == selected { "> " } else { "  " };
            let style = if i == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            let label = format!("{} — {}", name, info);
            blocks.push(vec![Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(box_char, style),
                Span::styled(label, style),
            ])]);
        }
    }

    let (fit, off, _) = picker_block_window(area, &blocks, selected, scroll_offset, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();
    let scroll = if blocks.len() > fit {
        Some((blocks.len(), off, fit))
    } else {
        None
    };
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.gpu_devices.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(Line::from(Span::styled(
            crate::t!("dialog.gpu_devices.help"),
            Style::default().fg(ACCENT),
        ))),
        lines,
        None,
        scroll,
    );
}

fn render_chat_template_file_picker(
    f: &mut Frame,
    area: Rect,
    _app: &App,
    entries: &[(String, String)],
    selected: usize,
) {
    let mut picker_lines: Vec<Line> = Vec::new();

    if entries.is_empty() {
        picker_lines.push(Line::from(Span::styled(
            crate::t!("dialog.chat_template.file.empty"),
            Style::default().fg(RED),
        )));
    } else {
        for (i, (name, _path)) in entries.iter().enumerate() {
            let marker = if i == selected { "> " } else { "  " };
            let style = if i == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(WHITE)
            };
            picker_lines.push(Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(name, style),
            ]));
        }
    }

    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.chat_template.file.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(Line::from(Span::styled(
            crate::t!("dialog.chat_template.file.help"),
            Style::default().fg(ACCENT),
        ))),
        picker_lines,
        None,
        None,
    );
}

/// The interactive directory browser behind the `b` / `d` keys of the empty
/// Models panel: one directory at a time, so the user can walk the filesystem.
#[allow(clippy::too_many_arguments)]
fn render_directory_picker(
    f: &mut Frame,
    area: Rect,
    title: &str,
    entries: &[DirEntry],
    selected: usize,
    scroll_offset: &mut usize,
    current_path: &std::path::Path,
    show_files: bool,
) {
    let title_span = Span::styled(
        title.to_string(),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    );

    if entries.is_empty() {
        render_picker_popup(
            f,
            area,
            title_span,
            None,
            vec![Line::from(Span::styled(
                crate::t!("dialog.directory_picker.empty"),
                Style::default().fg(RED),
            ))],
            None,
            None,
        );
        return;
    }

    let blocks: Vec<Vec<Line>> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let is_selected = i == selected;
            let name_style = if is_selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else if e.is_dir {
                Style::default().fg(BLUE)
            } else {
                Style::default().fg(WHITE)
            };
            let mut spans = vec![
                Span::styled(
                    if is_selected { "> " } else { "  " },
                    Style::default().fg(ACCENT),
                ),
                Span::styled(e.name.clone(), name_style),
            ];
            // Only real files carry a size; the "select here" row does not.
            if show_files && !e.is_dir && e.size > 0 {
                spans.push(Span::styled(
                    format!(
                        "  {}",
                        crate::tui::event::overlay::directory_picker::format_entry_size(e.size)
                    ),
                    Style::default().fg(MID_GRAY),
                ));
            }
            vec![Line::from(spans)]
        })
        .collect();

    // One line per row; 2 accounts for the help block in the popup chrome.
    let (fit, offset, _) = picker_block_window(area, &blocks, selected, scroll_offset, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(offset)
        .take(fit)
        .flat_map(|b| b.clone())
        .collect();

    render_picker_popup(
        f,
        area,
        title_span,
        Some(Line::from(Span::styled(
            crate::t!("dialog.directory_picker.help"),
            Style::default().fg(ACCENT),
        ))),
        lines,
        Some(Line::from(Span::styled(
            current_path.to_string_lossy().to_string(),
            Style::default().fg(MID_GRAY),
        ))),
        Some((blocks.len(), offset, fit)),
    );
}

struct LlamaServerPickerCtx<'a> {
    port: &'a str,
    threads: u32,
    threads_batch: u32,
    log_level: &'a str,
    webui: bool,
    selected_field: i32,
    mode_picker_selected: usize,
    editing: bool,
    edit_buffer: &'a str,
}

fn render_llama_server_picker(f: &mut Frame, area: Rect, ctx: LlamaServerPickerCtx<'_>) {
    let LlamaServerPickerCtx {
        port,
        threads,
        threads_batch,
        log_level,
        webui,
        selected_field,
        mode_picker_selected,
        editing,
        edit_buffer,
    } = ctx;
    let mut picker_lines: Vec<Line> = Vec::new();

    let port_marker = if selected_field == -1i32 { "> " } else { "  " };
    let port_val = if editing && selected_field == -1i32 {
        format!("{}|", edit_buffer)
    } else {
        port.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(port_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.llama_server.port"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(port_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    let threads_marker = if selected_field == 0i32 { "> " } else { "  " };
    let threads_val = if editing && selected_field == 0i32 {
        format!("{}|", edit_buffer)
    } else {
        threads.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(threads_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.llama_server.threads"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(threads_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    let threads_batch_marker = if selected_field == 1i32 { "> " } else { "  " };
    let threads_batch_val = if editing && selected_field == 1i32 {
        format!("{}|", edit_buffer)
    } else {
        threads_batch.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(threads_batch_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.llama_server.threads_batch"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(threads_batch_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    let mode_marker = if selected_field == 2i32 { "> " } else { "  " };
    let modes = crate::models::ServerMode::all();
    let mode_val = modes
        .get(mode_picker_selected)
        .map(|m| format!("{}", m))
        .unwrap_or_else(|| "Normal".to_string());
    picker_lines.push(Line::from(vec![
        Span::styled(mode_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.llama_server.mode"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(mode_val, Style::default().fg(WHITE)),
        Span::raw("  "),
        Span::styled(
            crate::t!("dialog.llama_server.nav_mode"),
            Style::default().fg(DIM_GRAY),
        ),
    ]));
    picker_lines.push(Line::from(""));

    let log_level_marker = if selected_field == 3i32 { "> " } else { "  " };
    picker_lines.push(Line::from(vec![
        Span::styled(log_level_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.llama_server.log_level"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(log_level.to_uppercase(), Style::default().fg(WHITE)),
        Span::raw("  "),
        Span::styled(
            crate::t!("dialog.llama_server.cycle_log"),
            Style::default().fg(DIM_GRAY),
        ),
    ]));
    picker_lines.push(Line::from(""));

    let webui_marker = if selected_field == 4i32 { "> " } else { "  " };
    let webui_val = if webui { "Enabled" } else { "Disabled" };
    picker_lines.push(Line::from(vec![
        Span::styled(webui_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.llama_server.webui"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(webui_val, Style::default().fg(WHITE)),
        Span::raw("  "),
        Span::styled(
            crate::t!("dialog.llama_server.toggle_webui"),
            Style::default().fg(DIM_GRAY),
        ),
    ]));
    if log_level != "trace" && log_level != "debug" {
        picker_lines.push(Line::from(""));
        picker_lines.push(Line::from(vec![Span::styled(
            crate::t!("dialog.llama_server.log_level_warning"),
            Style::default().fg(ACCENT),
        )]));
    }
    let footer = Line::from(vec![Span::styled(
        crate::t!("dialog.llama_server.close"),
        Style::default().fg(BLACK).bg(DIM_GRAY),
    )]);
    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.llama_server.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        None,
        picker_lines,
        Some(footer),
        None,
    );
}

fn render_model_settings_picker(
    f: &mut Frame,
    area: Rect,
    app: &App,
    entries: &[(String, String)],
    selected: usize,
) {
    let model_name = app
        .selected_model()
        .map(|m| m.display_name.clone())
        .unwrap_or_default();
    // Title shows only the filename without extension (the full display
    // name is a relative path and gets cut off in the narrow title).
    let model_title = app
        .selected_model()
        .and_then(|m| m.path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let title_text: String = if model_title.is_empty() {
        crate::t!("dialog.model_settings_picker.title").to_string()
    } else {
        crate::t_fmt!("dialog.model_settings_picker.title_model", model_title)
    };

    let blocks: Vec<Vec<Line>> = entries
        .iter()
        .enumerate()
        .map(|(i, (name, desc))| {
            let marker = if i == selected { "> " } else { "  " };
            let is_active = app
                .active_settings_profile()
                .is_some_and(|p| p.name == *name);
            let is_new_entry = i == 0;
            let style = if i == selected {
                Style::default()
                    .fg(BLACK)
                    .bg(ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else if is_active {
                Style::default().fg(GREEN).add_modifier(Modifier::BOLD)
            } else if is_new_entry {
                Style::default().fg(DIM_GRAY).add_modifier(Modifier::ITALIC)
            } else {
                Style::default().fg(WHITE)
            };
            let active_marker = if is_active { " ★" } else { "" };
            let mut block = vec![Line::from(vec![
                Span::styled(marker, Style::default().fg(ACCENT)),
                Span::styled(name.to_string(), style),
                Span::raw(active_marker),
            ])];
            if !desc.is_empty() {
                block.push(Line::from(Span::styled(
                    format!("    {}", desc),
                    Style::default().fg(DIM_GRAY),
                )));
            }
            // Show a diff of the parameters for the selected profile
            if i == selected
                && !is_new_entry
                && let Some(profile) = app.config.model_settings_profiles.get(&model_name, name)
            {
                let parts = crate::tui::settings::model_settings_diff_parts(
                    &app.settings,
                    &profile.settings,
                );
                // Divider separating the description from the diff block
                block.push(Line::from(Span::styled(
                    "  ─────────────────────".to_string(),
                    Style::default().fg(MID_GRAY),
                )));
                if parts.is_empty() {
                    block.push(Line::from(Span::styled(
                        format!("    {}", crate::t!("dialog.model_settings_picker.no_diff")),
                        Style::default().fg(DIM_GRAY),
                    )));
                } else {
                    for part in parts {
                        block.push(Line::from(Span::styled(
                            format!("    {}", part),
                            Style::default().fg(DIM_GRAY),
                        )));
                    }
                }
            }
            // Blank line between profiles for readability
            if i + 1 < entries.len() {
                block.push(Line::from(""));
            }
            block
        })
        .collect();

    let (fit, off, _) = picker_block_window(area, &blocks, selected, &mut 0usize, 2);
    let lines: Vec<Line> = blocks
        .iter()
        .skip(off)
        .take(fit)
        .flatten()
        .cloned()
        .collect();

    let help = Line::from(vec![Span::styled(
        crate::t!("dialog.model_settings_picker.help"),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    )]);

    render_picker_popup(
        f,
        area,
        Span::styled(
            title_text,
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Some(help),
        lines,
        None,
        None,
    );
}

fn render_profile_create(
    f: &mut Frame,
    area: Rect,
    name: &str,
    description: &str,
    editing: bool,
    edit_buffer: &str,
    field: i32,
) {
    let mut picker_lines: Vec<Line> = Vec::new();

    // Name field
    let name_marker = if field == 0 { "> " } else { "  " };
    let name_val = if editing && field == 0 {
        format!("{}|", edit_buffer)
    } else if name.is_empty() {
        crate::t!("dialog.profile_create.name_placeholder").to_string()
    } else {
        name.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(name_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.profile_create.name"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(name_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    // Description field
    let desc_marker = if field == 1 { "> " } else { "  " };
    let desc_val = if editing && field == 1 {
        format!("{}|", edit_buffer)
    } else if description.is_empty() {
        crate::t!("dialog.profile_create.description_placeholder").to_string()
    } else {
        description.to_string()
    };
    picker_lines.push(Line::from(vec![
        Span::styled(desc_marker, Style::default().fg(ACCENT)),
        Span::styled(
            crate::t!("dialog.profile_create.description"),
            Style::default().fg(ACCENT),
        ),
        Span::raw(": "),
        Span::styled(desc_val, Style::default().fg(WHITE)),
    ]));
    picker_lines.push(Line::from(""));

    let footer = Line::from(vec![Span::styled(
        crate::t!("dialog.profile_create.help"),
        Style::default().fg(BLACK).bg(DIM_GRAY),
    )]);

    render_picker_popup(
        f,
        area,
        Span::styled(
            crate::t!("dialog.profile_create.title"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        None,
        picker_lines,
        Some(footer),
        None,
    );
}
