//! Реальная навигация C# через локальный csharp-ls.

#[path = "real/support.rs"]
pub mod support;

use codeview_lsp::Language;
use support::{Fixture, NavigationCase, Site, TestResult};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <NuGetAudit>false</NuGetAudit>
  </PropertyGroup>
</Project>
"#;

// Промежуточные файлы MSBuild остаются во временном каталоге рядом с workspace.
const BUILD_PROPS: &str = r"<Project>
  <PropertyGroup>
    <BaseIntermediateOutputPath>../build/obj/</BaseIntermediateOutputPath>
    <BaseOutputPath>../build/bin/</BaseOutputPath>
  </PropertyGroup>
</Project>
";

const NUGET: &str = "<configuration><packageSources><clear /></packageSources></configuration>\n";

#[tokio::test]
#[ignore = "requires csharp-ls on PATH or CODEVIEW_CSHARP_LS, and the .NET 10 SDK"]
async fn csharp_resolves_project_method_without_changing_workspace() -> TestResult {
    let fixture = Fixture::new(
        Language::CSharp,
        "CODEVIEW_CSHARP_LS",
        &[
            ("Fixture.csproj", PROJECT),
            ("Directory.Build.props", BUILD_PROPS),
            ("NuGet.Config", NUGET),
            ("src/Helper.cs", "namespace Fixture;\npublic static class Helper\n{\n    public static string Normalize(string value) => value.Trim();\n}\n"),
            ("src/Consumer.cs", "namespace Fixture;\npublic static class Consumer\n{\n    public static string Run() => Helper.Normalize(\" x \");\n}\n"),
        ],
    )
    .await?;
    fixture
        .check_navigation(&NavigationCase {
            call: Site {
                path: "src/Consumer.cs",
                symbol: "Normalize",
            },
            definition: Site {
                path: "src/Helper.cs",
                symbol: "Normalize",
            },
            caller: Site {
                path: "src/Consumer.cs",
                symbol: "Run",
            },
        })
        .await
}
