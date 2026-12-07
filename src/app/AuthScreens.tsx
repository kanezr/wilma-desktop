import { useMemo, useState, type FormEvent, type ReactNode } from "react";
import {
  ArrowLeft,
  Eye,
  EyeOff,
  KeyRound,
  School,
  ShieldCheck,
  UserRound,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import schoolDirectory from "../wilma-schools.json";
import type { Language, NativeLoginResponse, WilmaAccount, WilmaRole } from "../lib/tauri";
import type { AuthErrorCode } from "./authErrors";
import { WindowTitleBar } from "./WindowTitleBar";

interface AuthFrameProps {
  language: Language;
  onLanguageChange: (language: Language) => void;
  children: ReactNode;
}

function LanguagePicker({
  language,
  onLanguageChange,
}: Pick<AuthFrameProps, "language" | "onLanguageChange">) {
  const { t } = useTranslation();

  return (
    <label className="auth-language">
      <span>{t("language")}</span>
      <select
        value={language}
        onChange={(event) => onLanguageChange(event.target.value as Language)}
        aria-label={t("language")}
      >
        <option value="en">English</option>
        <option value="fi">Suomi</option>
        <option value="sv">Svenska</option>
      </select>
    </label>
  );
}

function AuthFrame({ language, onLanguageChange, children }: AuthFrameProps) {
  const { t } = useTranslation();

  return (
    <main className="auth-page">
      <WindowTitleBar />
      <header className="auth-header">
        <div className="topbar-brand">
          <span className="brand-mark">W</span>
          <span className="brand-name">{t("appName")}</span>
        </div>
        <LanguagePicker
          language={language}
          onLanguageChange={onLanguageChange}
        />
      </header>
      <div className="auth-content">{children}</div>
      <footer className="auth-footer">{t("footer")}</footer>
    </main>
  );
}

interface NoticeScreenProps extends Pick<AuthFrameProps, "language" | "onLanguageChange"> {
  reviewOnly?: boolean;
  busy?: boolean;
  error?: string | null;
  onContinue: () => void;
}

export function NoticeScreen({
  language,
  onLanguageChange,
  reviewOnly = false,
  busy = false,
  error,
  onContinue,
}: NoticeScreenProps) {
  const { t } = useTranslation();
  const [accepted, setAccepted] = useState(false);

  return (
    <AuthFrame language={language} onLanguageChange={onLanguageChange}>
      <section className="auth-card notice-card" aria-labelledby="notice-title">
        <div className="auth-icon"><ShieldCheck size={23} aria-hidden="true" /></div>
        <p className="eyebrow">{t("noticeIntro")}</p>
        <h1 id="notice-title">{t("noticeTitle")}</h1>
        <ul className="notice-points">
          <li>{t("noticeUnofficial")}</li>
          <li>{t("noticeSessions")}</li>
          <li>{t("noticeRules")}</li>
          <li>{t("noticeLocal")}</li>
        </ul>
        {error ? <p className="auth-error" role="alert">{error}</p> : null}
        {!reviewOnly ? (
          <label className="check-row notice-check">
            <input
              type="checkbox"
              checked={accepted}
              onChange={(event) => setAccepted(event.target.checked)}
            />
            <span>{t("noticeAcknowledge")}</span>
          </label>
        ) : null}
        <button
          className="primary-button auth-submit"
          type="button"
          disabled={busy || (!reviewOnly && !accepted)}
          onClick={onContinue}
        >
          {busy ? t("savingNotice") : reviewOnly ? t("done") : t("continue")}
        </button>
      </section>
    </AuthFrame>
  );
}

export interface LoginFormValues {
  school: { name: string; url: string };
  label: string;
  username: string;
  password: string;
  rememberMe: boolean;
}

interface LoginScreenProps extends Pick<AuthFrameProps, "language" | "onLanguageChange"> {
  initialAccount?: WilmaAccount;
  busy: boolean;
  error: AuthErrorCode | null;
  onBack?: () => void;
  onSubmit: (values: LoginFormValues) => void;
}

const schools = schoolDirectory as { name: string; url: string }[];

export function LoginScreen({
  language,
  onLanguageChange,
  initialAccount,
  busy,
  error,
  onBack,
  onSubmit,
}: LoginScreenProps) {
  const { t } = useTranslation();
  const initialSchool = schools.find((school) => school.url === initialAccount?.url);
  const [search, setSearch] = useState(initialSchool?.name ?? "");
  const [schoolUrl, setSchoolUrl] = useState(initialSchool?.url ?? "");
  const [label, setLabel] = useState(initialAccount?.label ?? "");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [rememberMe, setRememberMe] = useState(false);
  const [passwordVisible, setPasswordVisible] = useState(false);

  const matches = useMemo(() => {
    const query = search.trim().toLocaleLowerCase();
    if (query.length < 2) return [];
    return schools
      .filter(
        (school) =>
          school.name.toLocaleLowerCase().includes(query) ||
          school.url.toLocaleLowerCase().includes(query),
      )
      .slice(0, 100);
  }, [search]);

  const selectedSchool = schools.find((school) => school.url === schoolUrl);

  const updateSchool = (url: string) => {
    const nextSchool = schools.find((school) => school.url === url);
    if (!nextSchool) return;
    if (
      !label ||
      label === selectedSchool?.name ||
      label === initialAccount?.label
    ) {
      setLabel(nextSchool.name);
    }
    setSchoolUrl(url);
    setSearch(nextSchool.name);
  };

  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!selectedSchool || !username.trim() || !password) return;
    onSubmit({
      school: selectedSchool,
      label: label.trim() || selectedSchool.name,
      username: username.trim(),
      password,
      rememberMe,
    });
  };

  return (
    <AuthFrame language={language} onLanguageChange={onLanguageChange}>
      <form className="auth-card login-card" onSubmit={submit}>
        {onBack ? (
          <button
            className="secondary-button login-back-button"
            type="button"
            onClick={onBack}
            disabled={busy}
          >
            <ArrowLeft size={16} aria-hidden="true" />
            {t("backToWilma")}
          </button>
        ) : null}
        <div className="auth-icon"><KeyRound size={22} aria-hidden="true" /></div>
        <p className="eyebrow">{t("secureSignIn")}</p>
        <h1>{t("loginTitle")}</h1>
        <p className="auth-description">{t("loginDescription")}</p>

        <label className="field-label" htmlFor="school-search">{t("school")}</label>
        <input
          id="school-search"
          type="search"
          value={search}
          onChange={(event) => {
            const value = event.target.value;
            setSearch(value);
            const normalized = value.trim().toLocaleLowerCase();
            if (
              selectedSchool &&
              !selectedSchool.name.toLocaleLowerCase().includes(normalized) &&
              !selectedSchool.url.toLocaleLowerCase().includes(normalized)
            ) {
              setSchoolUrl("");
            }
          }}
          placeholder={t("searchSchools")}
          autoComplete="off"
          aria-controls="school-options"
        />
        <select
          id="school-options"
          value={schoolUrl}
          onChange={(event) => updateSchool(event.target.value)}
          required
          size={matches.length > 0 ? Math.min(matches.length + (schoolUrl ? 0 : 1), 6) : 1}
          aria-label={t("chooseSchool")}
        >
          <option value="" disabled>{t("chooseSchool")}</option>
          {matches.map((school) => (
            <option value={school.url} key={school.url}>{school.name}</option>
          ))}
        </select>
        {search.trim().length >= 2 && matches.length === 0 ? (
          <p className="field-hint">{t("noSchoolsFound")}</p>
        ) : null}

        <label className="field-label" htmlFor="account-label">{t("accountLabel")}</label>
        <input
          id="account-label"
          value={label}
          onChange={(event) => setLabel(event.target.value)}
          maxLength={120}
          required
        />
        <p className="field-hint">{t("accountLabelHelp")}</p>

        <label className="field-label" htmlFor="wilma-username">{t("username")}</label>
        <input
          id="wilma-username"
          value={username}
          onChange={(event) => setUsername(event.target.value)}
          autoComplete="username"
          required
        />

        <label className="field-label" htmlFor="wilma-password">{t("password")}</label>
        <div className="password-field">
          <input
            id="wilma-password"
            type={passwordVisible ? "text" : "password"}
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            autoComplete="off"
            required
          />
          <button
            className="password-toggle"
            type="button"
            onClick={() => setPasswordVisible((visible) => !visible)}
            aria-label={t(passwordVisible ? "hidePassword" : "showPassword")}
          >
            {passwordVisible ? <EyeOff size={17} /> : <Eye size={17} />}
          </button>
        </div>

        <label className="check-row remember-check">
          <input
            type="checkbox"
            checked={rememberMe}
            onChange={(event) => setRememberMe(event.target.checked)}
          />
          <span>{t("rememberMe")}</span>
        </label>
        <p className="field-hint remember-help">{t("rememberMeHelp")}</p>

        {error ? (
          <p className="auth-error" role="alert">{t(error)}</p>
        ) : null}
        <button
          className="primary-button auth-submit"
          type="submit"
          disabled={busy || !selectedSchool || !username.trim() || !password}
        >
          {busy ? t("signingIn") : t("signIn")}
        </button>
      </form>
    </AuthFrame>
  );
}

interface RestoringScreenProps extends Pick<AuthFrameProps, "language" | "onLanguageChange"> {}

export function RestoringScreen({ language, onLanguageChange }: RestoringScreenProps) {
  const { t } = useTranslation();

  return (
    <AuthFrame language={language} onLanguageChange={onLanguageChange}>
      <section className="auth-card restoring-card" role="status">
        <div className="auth-icon"><KeyRound size={22} aria-hidden="true" /></div>
        <h1>{t("restoringSession")}</h1>
        <div className="loading-bar" aria-hidden="true"><span /></div>
      </section>
    </AuthFrame>
  );
}

export function LoadingScreen({ language, onLanguageChange }: RestoringScreenProps) {
  const { t } = useTranslation();

  return (
    <AuthFrame language={language} onLanguageChange={onLanguageChange}>
      <section className="auth-card restoring-card" role="status">
        <div className="auth-icon"><ShieldCheck size={22} aria-hidden="true" /></div>
        <h1>{t("loading")}</h1>
        <div className="loading-bar" aria-hidden="true"><span /></div>
      </section>
    </AuthFrame>
  );
}

interface RoleScreenProps extends Pick<AuthFrameProps, "language" | "onLanguageChange"> {
  login: NativeLoginResponse;
  busy: boolean;
  error: AuthErrorCode | null;
  onChoose: (index: number) => void;
}

function roleTitle(role: WilmaRole, t: ReturnType<typeof useTranslation>["t"]): string {
  if (role.type === "student") return t("roleStudent");
  if (role.type === "guardian") return t("roleGuardian");
  return t("roleStaff");
}

export function RoleScreen({
  language,
  onLanguageChange,
  login,
  busy,
  error,
  onChoose,
}: RoleScreenProps) {
  const { t } = useTranslation();
  const [selected, setSelected] = useState(login.selectedRole ?? 0);

  return (
    <AuthFrame language={language} onLanguageChange={onLanguageChange}>
      <section className="auth-card role-card" aria-labelledby="roles-title">
        <div className="auth-icon"><UserRound size={22} aria-hidden="true" /></div>
        <p className="eyebrow">{t("secureSignIn")}</p>
        <h1 id="roles-title">{t("rolesTitle")}</h1>
        <p className="auth-description">{t("rolesDescription")}</p>
        <div className="role-list" role="radiogroup" aria-label={t("rolesTitle")}>
          {login.roles.map((role, index) => (
            <button
              type="button"
              className={`role-option ${selected === index ? "is-selected" : ""}`}
              role="radio"
              aria-checked={selected === index}
              onClick={() => setSelected(index)}
              key={`${role.slug}-${index}`}
            >
              <span className="role-option-icon"><School size={18} aria-hidden="true" /></span>
              <span className="role-option-copy">
                <strong>{role.name || roleTitle(role, t)}</strong>
                <small>
                  {roleTitle(role, t)}
                  {role.schools.length > 0 ? ` · ${role.schools.map((school) => school.caption).join(", ")}` : ""}
                </small>
              </span>
              <span className="role-radio" aria-hidden="true" />
            </button>
          ))}
        </div>
        {error ? <p className="auth-error" role="alert">{t(error)}</p> : null}
        <button
          className="primary-button auth-submit"
          type="button"
          disabled={busy || !login.roles[selected]}
          onClick={() => onChoose(selected)}
        >
          {busy ? t("loadingRole") : t("selectRole")}
        </button>
      </section>
    </AuthFrame>
  );
}

