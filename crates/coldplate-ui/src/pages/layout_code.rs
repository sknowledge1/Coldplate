use coldplate_ipc::i18n::{tr, trf};

use super::drawing::{DEPTH, Kind, Node, leave_out_pictures};
use super::model::{LayoutCode, MOST_CODE};
use super::palette::Colour;
use super::xaml::{self, Defaults};

const XML: &str = "http://www.w3.org/XML/1998/namespace";
const FAULT: Colour = Colour::rgb(0xC6_2828);

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Fine,
    Partly { pictures: bool },
    Faulty(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub node: Node,
    pub answer: Answer,
}

pub fn pictures(node: &Node) -> Vec<String> {
    let mut found = Vec::new();
    collect_pictures(node, &mut found);
    found
}

fn collect_pictures(node: &Node, found: &mut Vec<String>) {
    if let Kind::Image { path } = &node.kind
        && !path.is_empty()
    {
        found.push(path.clone());
    }
    for child in &node.children {
        collect_pictures(child, found);
    }
}

fn from_the_declaration(code: &str) -> &str {
    let trimmed = code.trim_start();
    if trimmed.starts_with("<?xml ") {
        trimmed
    } else {
        code
    }
}

fn left_open(code: &str) -> Vec<&str> {
    let mut open = Vec::new();
    let mut rest = code;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        let aside = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")]
            .into_iter()
            .find(|(begin, _)| rest.starts_with(begin));
        if let Some((_, end)) = aside {
            let Some(at) = rest.find(end) else { break };
            rest = &rest[at + end.len()..];
            continue;
        }
        let tag = opening_tag(rest);
        rest = &rest[tag.len()..];
        if tag.starts_with("</") {
            open.pop();
        } else if !tag.ends_with("/>") {
            let name = tag[1..].trim_end_matches('>');
            open.push(name.split_ascii_whitespace().next().unwrap_or(name));
        }
    }
    open.reverse();
    open
}

fn within_a_control(code: &str) -> Result<Option<String>, String> {
    let document = roxmltree::Document::parse(code).map_err(|error| {
        if matches!(error, roxmltree::Error::UnclosedRootNode) {
            let line = code.split('\n').count();
            let last = code.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            // i18n: XAML code that stops too early: {0} and {1} are the line and the place in
            // i18n: the line where it ends, {2} is one or more names of elements, such as "Border"
            return trf(
                "The code ends at line {0}, character {1}, but these elements are not closed: {2}.",
                &[&line, &last, &left_open(code).join(", ")],
            );
        }
        let at = error.pos();
        // i18n: {0} and {1} are the line and the place in the line where XAML code cannot be read
        trf(
            "The code cannot be read at line {0}, character {1}.",
            &[&at.row, &at.col],
        )
    })?;
    let root = document.root_element();
    let name = root.tag_name().name();
    let resources = format!("{name}.Resources");
    let own_resources = root
        .children()
        .any(|child| child.tag_name().name() == resources);
    Ok((name != "UserControl" && !own_resources)
        .then(|| format!("<UserControl>{}</UserControl>", &code[root.range()])))
}

fn new_line(depth: usize) -> String {
    format!("\n{}", "   ".repeat(depth))
}

fn opening_tag(whole: &str) -> &str {
    let mut quote = None;
    for (at, letter) in whole.char_indices() {
        match (quote, letter) {
            (None, '>') => return &whole[..=at],
            (None, '"' | '\'') => quote = Some(letter),
            (Some(open), _) if open == letter => quote = None,
            _ => {}
        }
    }
    whole
}

fn tidied_tag(tag: &str, depth: usize, out: &mut String) {
    let inner = tag.trim_start_matches('<').trim_end_matches('>');
    let (inner, end) = match inner.strip_suffix('/') {
        Some(inner) => (inner, " />"),
        None => (inner, ">"),
    };
    let (name, mut rest) = inner
        .split_once(|letter: char| letter.is_ascii_whitespace())
        .unwrap_or((inner, ""));
    out.push('<');
    out.push_str(name);
    while let Some((key, after)) = rest.split_once('=') {
        let value = after.trim_ascii_start();
        let closing = value
            .chars()
            .next()
            .and_then(|quote| Some(value[1..].find(quote)? + 2));
        let Some(closing) = closing else { break };
        out.push_str(&new_line(depth + 1));
        out.push_str(key.trim_ascii());
        out.push('=');
        out.push_str(&value[..closing]);
        rest = &value[closing..];
    }
    out.push_str(end);
}

fn tidied(code: &str, node: roxmltree::Node, depth: usize, out: &mut String) {
    let whole = &code[node.range()];
    if !node.is_element() || depth > DEPTH {
        out.push_str(whole);
        return;
    }
    let tag = opening_tag(whole);
    tidied_tag(tag, depth, out);
    let blank = |child: &roxmltree::Node| {
        child.is_text() && code[child.range()].bytes().all(|b| b.is_ascii_whitespace())
    };
    let inside: Vec<_> = node.children().filter(|child| !blank(child)).collect();
    let keeps_spaces = node.attribute((XML, "space")) == Some("preserve");
    let words = whole.contains("<![CDATA[") || inside.iter().any(roxmltree::Node::is_text);
    let last = node.last_child();
    let Some(last) = last.filter(|_| !(inside.is_empty() || words || keeps_spaces)) else {
        out.push_str(&whole[tag.len()..]);
        return;
    };
    for child in inside {
        out.push_str(&new_line(depth + 1));
        tidied(code, child, depth + 1, out);
    }
    out.push_str(&new_line(depth));
    out.push_str(&code[last.range().end..node.range().end]);
}

pub fn tidy(code: &str) -> Option<String> {
    let code = from_the_declaration(code);
    let document = roxmltree::Document::parse(code).ok()?;
    let mut out = String::with_capacity(code.len());
    for (place, part) in document.root().children().enumerate() {
        if place > 0 {
            out.push('\n');
        }
        tidied(code, part, 0, &mut out);
    }
    let head = code
        .trim_start()
        .strip_prefix("<?xml ")
        .and_then(|rest| rest.split_once("?>"));
    if let Some((declared, _)) = head
        && !out.starts_with("<?xml ")
    {
        out = format!("<?xml {declared}?>\n{out}");
    }
    (out.len() <= MOST_CODE).then_some(out)
}

pub fn read(code: &LayoutCode, known_pictures: &[String]) -> Drawn {
    let faulty = |words: String| Drawn {
        node: Node::panel(FAULT),
        answer: Answer::Faulty(words),
    };
    if code.text.trim().is_empty() {
        return faulty(tr("There is no code yet."));
    }
    if code.text.len() > MOST_CODE {
        return faulty(tr("The code is too long."));
    }
    let text = from_the_declaration(&code.text);
    let wrapped = match within_a_control(text) {
        Ok(wrapped) => wrapped,
        Err(words) => return faulty(words),
    };
    let defaults = Defaults {
        size: code.size,
        colour: code.colour,
    };
    match xaml::translate(wrapped.as_deref().unwrap_or(text), defaults) {
        Ok(read) => {
            let mut node = read.node;
            let cut = node.settle_to(DEPTH);
            let pictures = leave_out_pictures(&mut node, known_pictures);
            Drawn {
                node,
                answer: if pictures || cut || read.approximate {
                    Answer::Partly { pictures }
                } else {
                    Answer::Fine
                },
            }
        }
        Err(_) => faulty(tr("The code cannot be read.")),
    }
}

macro_rules! control {
    ($inside:literal) => {
        concat!(
            "<UserControl xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\"\n",
            "             xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\"\n",
            "             x:Name=\"this\">\n",
            $inside,
            "</UserControl>\n"
        )
    };
}

pub const START: &str = control!("  <Grid Background=\"#FF16202B\">\n  </Grid>\n");

pub fn examples() -> Vec<(String, &'static str)> {
    vec![
        (
            tr("Text"),
            control!(
                r##"  <Grid Background="#FF16202B">
    <TextBlock Text="Coldplate"
               FontSize="26" Foreground="#FF7FD1C2"
               HorizontalAlignment="Center" VerticalAlignment="Center" />
  </Grid>
"##
            ),
        ),
        (
            tr("Text in Two Languages"),
            r##"<UserControl xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
             xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
             xmlns:sys="clr-namespace:System;assembly=mscorlib"
             x:Name="this">
  <UserControl.Resources>
    <x:Array x:Key="words" Type="{x:Type sys:String}">
      <sys:String>Loop temperature</sys:String>
      <sys:String>Temperatur im Kreislauf</sys:String>
    </x:Array>
  </UserControl.Resources>
  <TextBlock Text="{Binding Converter={StaticResource LanguageConverter}, ConverterParameter={StaticResource words}}"
             FontSize="18" Foreground="#FFFFFFFF"
             HorizontalAlignment="Center" VerticalAlignment="Center" />
</UserControl>
"##,
        ),
        (
            tr("Rectangle"),
            control!(
                r##"  <Rectangle Fill="#FF1F6F78" Stroke="#FFB8E6DE" StrokeThickness="2"
             RadiusX="10" RadiusY="10" Margin="8" />
"##
            ),
        ),
        (
            tr("Circle"),
            control!(
                r##"  <Ellipse Width="110" Height="110"
           Fill="#FF8A3F5D" Stroke="#FFF2C4D3" StrokeThickness="4"
           HorizontalAlignment="Center" VerticalAlignment="Center" />
"##
            ),
        ),
        (
            tr("Border"),
            control!(
                r##"  <Border Background="#FF243447" BorderBrush="#FFE0A84B"
          BorderThickness="3" CornerRadius="14" Padding="12">
    <TextBlock Text="Coldplate" Foreground="#FFFFFFFF" VerticalAlignment="Center" />
  </Border>
"##
            ),
        ),
        (
            tr("Icon"),
            control!(
                r##"  <PackIcon Kind="Thermometer" Width="80" Height="80" Foreground="#FFE0A84B"
            HorizontalAlignment="Center" VerticalAlignment="Center" />
"##
            ),
        ),
        // i18n: an example of XAML code that draws nothing yet
        (tr("Empty"), control!("  <Grid>\n  </Grid>\n")),
        (
            // i18n: an example of XAML code that shows the date and the time of day
            tr("Date + Time"),
            control!(
                r##"  <Border Background="#FF16202B" CornerRadius="8" Padding="12">
    <StackPanel VerticalAlignment="Center">
      <TextBlock Text="{Binding Path=TimeNow, StringFormat='T'}"
                 FontSize="32" Foreground="#FFFFFFFF" HorizontalAlignment="Center" />
      <TextBlock Text="{Binding Path=TimeNow, StringFormat='D'}"
                 FontSize="14" Foreground="#FF9FB3C8" HorizontalAlignment="Center" />
      <TextBlock Text="{Binding Path=TimeUtcNow, StringFormat='{}{0:HH:mm} UTC'}"
                 FontSize="14" Foreground="#FF7FD1C2" Margin="0,8,0,0" HorizontalAlignment="Center" />
    </StackPanel>
  </Border>
"##
            ),
        ),
        (
            tr("Name and Value"),
            control!(
                r##"  <Border Background="#FF16202B" CornerRadius="8" Padding="12">
    <StackPanel VerticalAlignment="Center">
      <TextBlock Text="{Binding ElementName=this, Path=DataContext.DataName}"
                 FontSize="14" Foreground="#FF9FB3C8" />
      <StackPanel Orientation="Horizontal">
        <TextBlock Text="{Binding ElementName=this, Path=DataContext.Value, StringFormat={}{0:F1}}"
                   FontSize="34" Foreground="#FFFFFFFF" />
        <TextBlock Text="{Binding ElementName=this, Path=DataContext.Unit}"
                   FontSize="18" Foreground="#FFFFFFFF" Margin="8,14,0,0" />
      </StackPanel>
    </StackPanel>
  </Border>
"##
            ),
        ),
        (
            tr("Colour by Value"),
            control!(
                r##"  <Ellipse Width="100" Height="100" HorizontalAlignment="Center" VerticalAlignment="Center">
    <Ellipse.Style>
      <Style TargetType="Ellipse">
        <Setter Property="Fill" Value="#FF3E8E7E" />
        <Style.Triggers>
          <DataTrigger Value="True" Binding="{Binding ElementName=this, Path=DataContext.Value, Converter={StaticResource CompareGreaterConverter}, ConverterParameter=35}">
            <Setter Property="Fill" Value="#FFE0A84B" />
          </DataTrigger>
          <DataTrigger Value="True" Binding="{Binding ElementName=this, Path=DataContext.Value, Converter={StaticResource CompareGreaterConverter}, ConverterParameter=45}">
            <Setter Property="Fill" Value="#FFC2513F" />
          </DataTrigger>
        </Style.Triggers>
      </Style>
    </Ellipse.Style>
  </Ellipse>
"##
            ),
        ),
        (
            tr("Value with a Warning"),
            control!(
                r##"  <Grid Background="#FF16202B">
    <TextBlock Text="{Binding ElementName=this, Path=DataContext.Value, StringFormat={}{0:F1}}"
               FontSize="30" Foreground="#FFFFFFFF"
               HorizontalAlignment="Center" VerticalAlignment="Center" />
    <PackIcon Kind="Alert" Width="32" Height="32" Margin="8" Foreground="#FFC2513F"
              HorizontalAlignment="Right" VerticalAlignment="Top" Visibility="Collapsed">
      <PackIcon.Style>
        <Style>
          <Style.Triggers>
            <DataTrigger Value="True" Binding="{Binding ElementName=this, Path=DataContext.Value, Converter={StaticResource CompareGreaterConverter}, ConverterParameter=40}">
              <Setter Property="Visibility" Value="Visible" />
            </DataTrigger>
          </Style.Triggers>
        </Style>
      </PackIcon.Style>
    </PackIcon>
  </Grid>
"##
            ),
        ),
        (
            tr("Turning Icon"),
            control!(
                r##"  <PackIcon Kind="Fan" Width="90" Height="90" Foreground="#FF7FD1C2"
            HorizontalAlignment="Center" VerticalAlignment="Center">
    <PackIcon.RenderTransform>
      <RotateTransform Angle="0" />
    </PackIcon.RenderTransform>
    <PackIcon.Triggers>
      <EventTrigger RoutedEvent="Loaded">
        <BeginStoryboard>
          <Storyboard RepeatBehavior="Forever">
            <DoubleAnimation Storyboard.TargetProperty="(UIElement.RenderTransform).(RotateTransform.Angle)"
                             From="0" To="360" Duration="0:0:2" />
          </Storyboard>
        </BeginStoryboard>
      </EventTrigger>
    </PackIcon.Triggers>
  </PackIcon>
"##
            ),
        ),
        (
            tr("Blinking above a Value"),
            control!(
                r##"  <Rectangle Fill="#FFC2513F" RadiusX="8" RadiusY="8" Visibility="Collapsed">
    <Rectangle.Style>
      <Style TargetType="Rectangle">
        <Style.Triggers>
          <DataTrigger Value="True" Binding="{Binding ElementName=this, Path=DataContext.Value, Converter={StaticResource CompareGreaterConverter}, ConverterParameter=40}">
            <Setter Property="Visibility" Value="Visible" />
          </DataTrigger>
        </Style.Triggers>
      </Style>
    </Rectangle.Style>
    <Rectangle.Triggers>
      <EventTrigger RoutedEvent="Loaded">
        <BeginStoryboard>
          <Storyboard RepeatBehavior="Forever" AutoReverse="True">
            <DoubleAnimation Storyboard.TargetProperty="Opacity" From="1" To="0.2" Duration="0:0:1" />
          </Storyboard>
        </BeginStoryboard>
      </EventTrigger>
    </Rectangle.Triggers>
  </Rectangle>
"##
            ),
        ),
    ]
}

pub const GROUPS: [i32; 2] = [6, 12];

pub struct Piece {
    pub element: &'static str,
    pub words: String,
    pub code: &'static str,
}

pub fn pieces() -> Vec<Piece> {
    let piece = |element, words, code| Piece {
        element,
        words,
        code,
    };
    vec![
        piece(
            "<TextBlock/>",
            tr("Text"),
            "<TextBlock Text=\"Coldplate\" FontSize=\"16\" Foreground=\"#FFFFFFFF\" />",
        ),
        piece(
            "<PackIcon/>",
            tr("Icon"),
            "<PackIcon Kind=\"Fan\" Width=\"32\" Height=\"32\" Foreground=\"#FFFFFFFF\" />",
        ),
        piece(
            "<Rectangle/>",
            tr("Rectangle"),
            "<Rectangle Width=\"80\" Height=\"40\" Fill=\"#FF1F6F78\" />",
        ),
        piece(
            "<Ellipse/>",
            tr("Circle"),
            "<Ellipse Width=\"40\" Height=\"40\" Fill=\"#FF8A3F5D\" />",
        ),
        piece(
            "<Line/>",
            tr("Line"),
            "<Line X1=\"0\" Y1=\"5\" X2=\"80\" Y2=\"5\" Stroke=\"#FFE0A84B\" StrokeThickness=\"3\" />",
        ),
        piece(
            "<Polyline/>",
            // i18n: a button that inserts XAML code for a line with corners
            tr("Polyline"),
            "<Polyline Points=\"0,30 40,5 80,30\" Stroke=\"#FFE0A84B\" StrokeThickness=\"3\" />",
        ),
        piece(
            "<Grid/>",
            // i18n: a button that inserts XAML code for rows and columns
            tr("Rows and Columns"),
            "<Grid>\n  <Grid.RowDefinitions>\n    <RowDefinition Height=\"Auto\" />\n    <RowDefinition Height=\"*\" />\n  </Grid.RowDefinitions>\n  <Grid.ColumnDefinitions>\n    <ColumnDefinition Width=\"*\" />\n    <ColumnDefinition Width=\"*\" />\n  </Grid.ColumnDefinitions>\n</Grid>",
        ),
        piece(
            "<Border/>",
            tr("Border"),
            "<Border BorderBrush=\"#FFE0A84B\" BorderThickness=\"2\" CornerRadius=\"6\" Padding=\"6\">\n</Border>",
        ),
        piece(
            "<Canvas/>",
            // i18n: a button that inserts XAML code for an area where every part has a fixed place
            tr("Free Area"),
            "<Canvas>\n  <Ellipse Canvas.Left=\"10\" Canvas.Top=\"10\" Width=\"20\" Height=\"20\" Fill=\"#FF7FD1C2\" />\n</Canvas>",
        ),
        piece(
            "<StackPanel/>",
            // i18n: a button that inserts XAML code for parts below each other
            tr("Stack"),
            "<StackPanel Orientation=\"Vertical\">\n</StackPanel>",
        ),
        piece(
            "<WrapPanel/>",
            // i18n: a button that inserts XAML code for parts side by side that go on in the next line where the room ends
            tr("Wrapping Row"),
            "<WrapPanel Orientation=\"Horizontal\">\n</WrapPanel>",
        ),
        piece(
            "DateTime",
            tr("Date and Time"),
            "<StackPanel>\n  <TextBlock Text=\"{Binding Path=TimeNow, StringFormat='HH:mm:ss'}\" FontSize=\"24\" Foreground=\"#FFFFFFFF\" />\n  <TextBlock Text=\"{Binding Path=TimeNow, StringFormat='dddd, d MMMM yyyy'}\" FontSize=\"14\" Foreground=\"#FFFFFFFF\" />\n</StackPanel>",
        ),
        piece(
            "DataBinding",
            tr("Value"),
            "<TextBlock Text=\"{Binding ElementName=this, Path=DataContext.Value, StringFormat={}{0:F1}}\" FontSize=\"24\" Foreground=\"#FFFFFFFF\" />",
        ),
        piece(
            "Unit",
            tr("Unit"),
            "<TextBlock Text=\"{Binding ElementName=this, Path=DataContext.Unit}\" FontSize=\"16\" Foreground=\"#FFFFFFFF\" />",
        ),
    ]
}
