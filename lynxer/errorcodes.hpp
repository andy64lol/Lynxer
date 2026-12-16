#pragma once

// Stable numeric diagnostic codes (LE001 ...). Generated from
// lynxer/errorcodes.txt by scripts/gen-error-codes.py.
// The named codes in error.hpp remain the primary category names;
// these numbers give each diagnostic a short, greppable identifier.
// Both spellings work in `catch`, e.g. catch (LE001) and
// catch (binaryOperatorUnsupported).

#include <string>

namespace lynxer {

inline const char* leCodeFor(const std::string& name) {
    if (name == "binaryOperatorUnsupported") return "LE001";
    if (name == "charEscapeCharacterUnknown") return "LE002";
    if (name == "charEscapeUnterminated") return "LE003";
    if (name == "charLengthInvalid") return "LE004";
    if (name == "charUnterminated") return "LE005";
    if (name == "characterUnexpected") return "LE006";
    if (name == "classUnknown") return "LE007";
    if (name == "commentMultilineUnterminated") return "LE008";
    if (name == "deprecatedClassDeclaration") return "LE009";
    if (name == "deprecatedFunctionDeclaration") return "LE010";
    if (name == "deprecatedGlobalPrefix") return "LE011";
    if (name == "deprecatedOperator") return "LE012";
    if (name == "deprecatedTupleCoercion") return "LE013";
    if (name == "deprecatedWinApiBuiltin") return "LE014";
    if (name == "divisionByZero") return "LE015";
    if (name == "fieldAccessOnNone") return "LE016";
    if (name == "fieldUnknown") return "LE017";
    if (name == "foreverMissingBreak") return "LE018";
    if (name == "functionDuplicated") return "LE019";
    if (name == "functionUnknown") return "LE020";
    if (name == "integerLiteralOutOfRange") return "LE021";
    if (name == "iterateCountInvalid") return "LE022";
    if (name == "lintConversionMayLoseInformation") return "LE023";
    if (name == "lintTypeMismatch") return "LE024";
    if (name == "lintUnreachableStatement") return "LE025";
    if (name == "lintUnusedParameter") return "LE026";
    if (name == "lintUnusedVariable") return "LE027";
    if (name == "macroBodyExpected") return "LE028";
    if (name == "macroCodeblockUnterminated") return "LE029";
    if (name == "macroDeclarationExpected") return "LE030";
    if (name == "macroDuplicated") return "LE031";
    if (name == "macroExpansionLimitExceeded") return "LE032";
    if (name == "macroImportDuplicated") return "LE033";
    if (name == "macroInvocationUnterminated") return "LE034";
    if (name == "macroUnknown") return "LE035";
    if (name == "mainFunctionMissing") return "LE036";
    if (name == "methodUnknown") return "LE037";
    if (name == "moduleNameMissing") return "LE038";
    if (name == "moduleNotFound") return "LE039";
    if (name == "nameDuplicated") return "LE040";
    if (name == "nameUnknown") return "LE041";
    if (name == "nativeModuleLifecycleFailure") return "LE042";
    if (name == "nativeModuleLoadFailed") return "LE043";
    if (name == "nativeValueInvalid") return "LE044";
    if (name == "nativeValueNestingExceeded") return "LE045";
    if (name == "nativeValueResultNull") return "LE046";
    if (name == "nativeValueTooManyItems") return "LE047";
    if (name == "nativeValueTypeTagUnknown") return "LE048";
    if (name == "nativeValueTypeUnsupported") return "LE049";
    if (name == "numericValueExpected") return "LE050";
    if (name == "parameterExpected") return "LE051";
    if (name == "parserExpected") return "LE052";
    if (name == "rangeStepZero") return "LE053";
    if (name == "rangeTypeInvalid") return "LE054";
    if (name == "runtimeError") return "LE055";
    if (name == "setupFunctionMissing") return "LE056";
    if (name == "stringEscapeCharacterUnknown") return "LE057";
    if (name == "stringEscapeUnterminated") return "LE058";
    if (name == "stringUnterminated") return "LE059";
    if (name == "structHasNoField") return "LE060";
    if (name == "typeDuplicated") return "LE061";
    if (name == "typeUnknown") return "LE062";
    if (name == "unaryNumberRequired") return "LE063";
    if (name == "unaryOperatorUnsupported") return "LE064";
    if (name == "valueNotCallable") return "LE065";
    if (name == "valueTypeMismatch") return "LE066";
    if (name == "variableUnknown") return "LE067";
    if (name == "winApiCallFailed") return "LE068";
    if (name == "winApiFunctionUnknown") return "LE069";
    if (name == "winApiHandleInvalid") return "LE070";
    if (name == "winApiHostOnly") return "LE071";
    if (name == "winApiTestFailed") return "LE072";
    if (name == "winApiTimeout") return "LE073";
    if (name == "winApiUnavailable") return "LE074";
    return "LE000";
}

inline std::string namedCodeFor(const std::string& code) {
    if (code == "LE001") return "binaryOperatorUnsupported";
    if (code == "LE002") return "charEscapeCharacterUnknown";
    if (code == "LE003") return "charEscapeUnterminated";
    if (code == "LE004") return "charLengthInvalid";
    if (code == "LE005") return "charUnterminated";
    if (code == "LE006") return "characterUnexpected";
    if (code == "LE007") return "classUnknown";
    if (code == "LE008") return "commentMultilineUnterminated";
    if (code == "LE009") return "deprecatedClassDeclaration";
    if (code == "LE010") return "deprecatedFunctionDeclaration";
    if (code == "LE011") return "deprecatedGlobalPrefix";
    if (code == "LE012") return "deprecatedOperator";
    if (code == "LE013") return "deprecatedTupleCoercion";
    if (code == "LE014") return "deprecatedWinApiBuiltin";
    if (code == "LE015") return "divisionByZero";
    if (code == "LE016") return "fieldAccessOnNone";
    if (code == "LE017") return "fieldUnknown";
    if (code == "LE018") return "foreverMissingBreak";
    if (code == "LE019") return "functionDuplicated";
    if (code == "LE020") return "functionUnknown";
    if (code == "LE021") return "integerLiteralOutOfRange";
    if (code == "LE022") return "iterateCountInvalid";
    if (code == "LE023") return "lintConversionMayLoseInformation";
    if (code == "LE024") return "lintTypeMismatch";
    if (code == "LE025") return "lintUnreachableStatement";
    if (code == "LE026") return "lintUnusedParameter";
    if (code == "LE027") return "lintUnusedVariable";
    if (code == "LE028") return "macroBodyExpected";
    if (code == "LE029") return "macroCodeblockUnterminated";
    if (code == "LE030") return "macroDeclarationExpected";
    if (code == "LE031") return "macroDuplicated";
    if (code == "LE032") return "macroExpansionLimitExceeded";
    if (code == "LE033") return "macroImportDuplicated";
    if (code == "LE034") return "macroInvocationUnterminated";
    if (code == "LE035") return "macroUnknown";
    if (code == "LE036") return "mainFunctionMissing";
    if (code == "LE037") return "methodUnknown";
    if (code == "LE038") return "moduleNameMissing";
    if (code == "LE039") return "moduleNotFound";
    if (code == "LE040") return "nameDuplicated";
    if (code == "LE041") return "nameUnknown";
    if (code == "LE042") return "nativeModuleLifecycleFailure";
    if (code == "LE043") return "nativeModuleLoadFailed";
    if (code == "LE044") return "nativeValueInvalid";
    if (code == "LE045") return "nativeValueNestingExceeded";
    if (code == "LE046") return "nativeValueResultNull";
    if (code == "LE047") return "nativeValueTooManyItems";
    if (code == "LE048") return "nativeValueTypeTagUnknown";
    if (code == "LE049") return "nativeValueTypeUnsupported";
    if (code == "LE050") return "numericValueExpected";
    if (code == "LE051") return "parameterExpected";
    if (code == "LE052") return "parserExpected";
    if (code == "LE053") return "rangeStepZero";
    if (code == "LE054") return "rangeTypeInvalid";
    if (code == "LE055") return "runtimeError";
    if (code == "LE056") return "setupFunctionMissing";
    if (code == "LE057") return "stringEscapeCharacterUnknown";
    if (code == "LE058") return "stringEscapeUnterminated";
    if (code == "LE059") return "stringUnterminated";
    if (code == "LE060") return "structHasNoField";
    if (code == "LE061") return "typeDuplicated";
    if (code == "LE062") return "typeUnknown";
    if (code == "LE063") return "unaryNumberRequired";
    if (code == "LE064") return "unaryOperatorUnsupported";
    if (code == "LE065") return "valueNotCallable";
    if (code == "LE066") return "valueTypeMismatch";
    if (code == "LE067") return "variableUnknown";
    if (code == "LE068") return "winApiCallFailed";
    if (code == "LE069") return "winApiFunctionUnknown";
    if (code == "LE070") return "winApiHandleInvalid";
    if (code == "LE071") return "winApiHostOnly";
    if (code == "LE072") return "winApiTestFailed";
    if (code == "LE073") return "winApiTimeout";
    if (code == "LE074") return "winApiUnavailable";
    return code;
}

// True when either spelling refers to the same diagnostic category.
inline bool diagnosticCodesMatch(const std::string& left,
                                 const std::string& right) {
    return namedCodeFor(left) == namedCodeFor(right);
}

inline std::string displayCode(const std::string& name) {
    return std::string(leCodeFor(name)) + " " + name;
}

} // namespace lynxer
